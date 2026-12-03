# Fraud detection engine

A payment fraud detector written in Rust. A payment system sends it each transaction, and it answers within milliseconds with **allow**, **review** or **block**, together with the reasons. Flagged payments appear on a small web page where an analyst marks each one as _fraud_, a _false alarm_ or _unblock_, and that answer changes how the engine treats the account, device and IP address from then on.

I built it to learn Rust properly on a higher scale, develop a CLI in the process, and to have something real to show for, so every design decision is recorded with the alternatives I rejected in docs/design.md. I have also tried to be clear about what the measurements prove and what they do not. That part is in How well does it work?.

[![CI](https://github.com/Stray3rdBorn/messaging-app/actions/workflows/ci.yml/badge.svg)](https://github.com/Stray3rdBorn/Fraud-Detection-Engine-Rust/actions/workflows/ci.yml)
[![License: Apache 2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)

## What is in this

- **Nine rules** that each add points to a risk score. A score under 40 is allowed, 40 to 79 goes to review, and 80 or more is blocked.
- **A REST API** built with axum. Payments go to `POST /v1/evaluate`, and logins and password changes go to `POST /v1/account-events`.
- **State in Garnet** (Microsoft's Redis compatible server) for per user, per device and per IP history. **Postgres** keeps every decision, case and verdict.
- **An analyst page** in Next.js with login, roles, and the Fraud, False alarm and Unblock buttons.
- **Tools**: a test data generator, converters for two public datasets, a replay tool that scores the engine, and an HTTP load tester.
- **Tests and CI**: unit tests, a browser test for the analyst page, and a GitHub Actions workflow.

## Future objectives

- **The machine learning scorer.** The design includes one (train in Python, export to ONNX, load with `ort`), but I have not built it. The engine currently uses rules only, so nothing in this document measures a model.
- Items I left out on purpose are listed in [Limits](#limits-and-what-i-would-do-next).

## How it works

```
 payment system
      |  POST /v1/evaluate     POST /v1/account-events
      v
 +------------------- server (axum) -------------------+
 |  check API key, validate input, size limits         |
 |       |                                             |
 |       v                                             |
 |  [LOCK] user, device, IP                            |
 |  [READ] their state from Garnet                     |
 |  [RULES] nine rules add up a score                  |
 |  [WRITE] new state back to Garnet                   |
 |  [UNLOCK]                                           |
 +-------|---------------------------|-----------------+
         |                           | (in the background, in batches)
         v                           v
      Garnet                    Postgres
   (history, links,        (decisions, cases, verdicts,
    blocklist)                analyst accounts)

 analyst page (Next.js) --> its own server --> the API
```

The engine crate (`crates/engine`) never touches the network or the disk. It receives state, and returns a decision and the new state. This keeps the rules easy to test, and it lets the replay tool run them without any database.

A decision costs two calls to Garnet, one read and one write. The decision is written to Postgres afterwards in the background, so a slow database never delays a payment.

Every review or block opens a case. The analyst can then give one of three verdicts:

- **Fraud** blocks the account, the device and the IP address for 30 days.
- **False alarm** lowers that account's score by 30 for 7 days. It never lifts a block.
- **Unblock** is offered on blocked cases and lifts the blocks on the account, the device and the IP address.

## The nine rules

The defaults are in [`config/engine.toml`](config/engine.toml), and every number below can be changed there.

| Rule              | What it looks at                                                                                                          | Points                                                     |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| Blocklist         | A device, IP or account that was blocked by an analyst or seeded in advance                                               | 100                                                        |
| Linked accounts   | Several accounts on one device (strong) or one IP (weak) within 7 days, with extra points if one of them is blocked       | up to 60 per device, 20 per IP, 30 more for a blocked link |
| Impossible travel | A new city that would need a speed over 900 km/h and a distance over 100 km                                               | 60                                                         |
| Account takeover  | Failed logins, a recent password change, a new device and a large amount together. At least two signals are needed        | 30 plus 15 per extra signal                                |
| User velocity     | More than 5 payments in an hour by one user                                                                               | 4 per extra payment, up to 40                              |
| Entity velocity   | Many payments from one device (over 10 an hour) or one IP (over 20), regardless of the accounts                           | up to 30 and 15                                            |
| Amount anomaly    | An amount more than 5 spreads above that user's own average                                                               | up to 40                                                   |
| Account age       | A payment within an hour of signup                                                                                        | up to 40                                                   |
| New device        | A device that the user has not used before, counted only for users who know 2 devices or fewer. A larger amount adds more | 20 plus 20                                                 |

Each rule that fires adds a short reason such as `impossible travel: ...`, so it is always visible why a payment was flagged.

The device limit exists because a user who changes devices all the time makes "new device" meaningless. It also applies to the new device signal inside the account takeover rule.

## How well does it work?

I score the engine by replaying files of labeled payments through it. The labels are never shown to the engine. They are only used afterwards to count results. All numbers below come from `tools replay` on my laptop (specification in the next section).

### Detection

| Data                                              | Honest payments flagged | What it caught                                                                                                                       |
| ------------------------------------------------- | ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| My generator, 422,686 honest payments             | 0.33% (0.02% blocked)   | All 4,200 planted attack cases. A case counts as caught if any of its payments is flagged. 81.4% of all attack payments were flagged |
| Dataset 1 (e-commerce, 151,112 payments)          | 0.04% (0.03% blocked)   | 100% of the fraud made within a second of signup, but only 0.1% of its other fraud                                                   |
| Dataset 2 (bank, 2,512 payments, no fraud labels) | 4.86% (0.32% blocked)   | Nothing to measure, this file has honest payments only                                                                               |

How to read these results:

- **The generator numbers are the least convincing.** I wrote the attacks and the rules, so catching them shows that the rules do what I designed, and it does not show that they catch real fraud. The honest users in the generator are deliberately messy (shared household IP addresses, irregular amounts and times, several devices), but they are still my own invention.
- **Dataset 1 shows a real weakness.** Every user appears exactly once, so only three rules (account age, linked accounts and entity velocity) can run on it. Most of its fraud has nothing that these rules can see. Fraud made within a second of signup is trivial to catch, so the report can also be run without those rows.
- **Dataset 2 is honest traffic only.** Its device identifiers appear to be random for each payment, so the new device rule fires on 899 of its 2,512 payments. Alone it adds 20 points, which is below the review threshold of 40, so only the combinations count. The 4.86% that remain are mostly the linked accounts and new device rules together.
- **Every rule is exercised.** The report ends with a coverage table, and a test fails if any of the nine rules never fires on a labeled attack.

#### Comparison with simple rules

To check that nine rules are worth having, the report compares the engine with two single rules, each tuned to flag as many honest payments as the engine does (generator data):

| Method                                    | Honest payments flagged | Attack payments flagged |
| ----------------------------------------- | ----------------------- | ----------------------- |
| The engine, all nine rules                | 0.33%                   | 81.43%                  |
| Amount above a limit (limit 425.10)       | 0.33%                   | 2.58%                   |
| Payments per hour above a limit (limit 7) | 0.16%                   | 10.61%                  |

The per hour rule could not reach the engine's honest rate exactly because many users share the same hourly count.

#### Precision of each rule

For every rule, the report counts the flagged payments where that rule fired and shows how many were attacks (generator data):

| Rule              | Precision |
| ----------------- | --------- |
| Blocklist         | 100.0%    |
| Linked accounts   | 99.7%     |
| Impossible travel | 100.0%    |
| Account takeover  | 81.3%     |
| User velocity     | 97.9%     |
| Entity velocity   | 100.0%    |
| Amount anomaly    | 54.7%     |
| Account age       | 100.0%    |
| New device        | 84.2%     |

The amount anomaly rule is the weakest, and a test fails if any rule drops below 50%. The start of that rule (`amount_z_start`) was raised from 3 to 5 spreads after the first report showed it caused most of the honest false alarms. That value was tuned on my own generator, so it should be checked again on real traffic.

Reproduce all of this with:

```
cargo run --release -p tools -- generate data\g.jsonl
cargo run --release -p tools -- replay data\g.jsonl data\ds1.jsonl data\ds2.jsonl
cargo run --release -p tools -- replay data\ds1.jsonl --exclude ds1_instant_fraud
```

The report also has a threshold sweep (honest and attack payments flagged at scores of 20, 40, 60, 80, 100 and 120) so the trade-off is visible, instead of one selected threshold.

### Speed

**The machine:** Acer Aspire 3 (A315-24P) laptop, AMD Ryzen 3 7320U (4 cores, 8 threads, 2.4 GHz base, up to 4.1 GHz boost, 15 W), 8 GB LPDDR5, Windows. This is a budget laptop, and the load client, the engine and Garnet all ran on it at the same time.

| What                                                                         | Result                                                                                                |
| ---------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| The engine alone, replaying 461,186 payments on one thread                   | about 210,000 payments per second, median 1.1 µs, p99 3.7 µs                                          |
| Through the full HTTP API at full speed (3,000,000 requests, 64 connections) | **18,945 requests per second**, median 2.43 ms, p95 8.59 ms, p99 17.58 ms, slowest 136 ms, 0 failures |
| Through the HTTP API at a fixed 3,000 per second (300,000 requests, 100 s)   | held 3,000 per second, 0 failures, median 7.82 ms, p99 16.80 ms                                       |

p99 means that 99 out of 100 requests were faster than that value.

How the HTTP test was run:

- Garnet ran on the same laptop with Postgres switched off (`DATABASE_URL=off`), so these numbers do not include writing decisions to the database. I have not yet measured a run with Postgres on.
- The 3 million requests are the generated file played about 6 times. Each later pass gets new user, device and event ids and timestamps 40 days later, so the engine sees fresh events. IP addresses are reused, so shared IP counters grow larger than they would in real traffic.
- The full speed run sends as fast as the engine answers, so its latency includes waiting behind 63 other requests. It shows the top speed, not the cost of a single isolated request.
- The fixed rate run is meant to show latency under a steady load. On Windows, sleeping is only accurate to roughly 15 ms, so its latency is probably inflated and its median should be read as an upper bound.
- My original target was 5,000 payments per second. The full speed run is almost four times that, but I never ran a fixed 5,000 per second test, so I cannot state a latency at exactly that rate.

Results depend on the machine, so they can be repeated on another one:

```
tools load data\g.jsonl --events 3000000 --connections 64
tools load data\g.jsonl --events 300000 --rate 3000 --connections 128
```

## Run it yourself

### Requirements

- Rust 1.85 or newer (the project uses the 2024 edition)
- Node 22 for the analyst page
- Recommended: [Garnet](https://github.com/microsoft/garnet) (or any Redis compatible server) and Postgres. Without `GARNET_URL` the engine uses an in memory store that forgets everything on restart. Without `DATABASE_URL` there are no cases and no analyst login.

### 1. Configure the engine

```
git clone <this repo>
cd fraud-engine
copy .env.example .env
```

Open `.env` and fill it in. The API key needs at least 16 characters, and a random one is best. In the VS Code terminal on Windows:

```
$b = New-Object byte[] 32; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($b); ($b | ForEach-Object { $_.ToString("x2") }) -join ""
```

On Linux or macOS, `openssl rand -hex 32` does the same.

| Setting              | What it does                                                                                                                                          |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `API_KEY`            | Required. Every request except `/health` must send it in the `x-api-key` header.                                                                      |
| `GARNET_URL`         | Optional. For example `redis://:password@127.0.0.1:6380`. Leave it out for the in memory store.                                                       |
| `DATABASE_URL`       | Optional. For example `postgres://user:password@127.0.0.1:5432/fraud`. Set it to `off` to keep the database off even when `.env` contains an address. |
| `BIND_ADDR`          | Where to listen. Default `127.0.0.1:3000`.                                                                                                            |
| `ENGINE_CONFIG`      | Path to a rule settings file such as `config/engine.toml`. Default: built in values.                                                                  |
| `CLOCK_SKEW_SECONDS` | How far a payment's timestamp may be from the current time. Default 300. `off` is only for replaying old test data, never for real traffic.           |

Real environment variables take priority over `.env`. This is the Garnet start command I use, as an example:

```
garnet-server --auth Password --password <your password> --bind 127.0.0.1 --port 6380
```

Create an empty Postgres database called `fraud` and a user that owns it. The engine creates its own tables and updates them on start up when needed.

### 2. Start the engine

```
cargo run --release -p server
```

The start up log shows the active settings: the rule settings in use, `database: Postgres` or `off`, and `store: Garnet` or in memory.

### 3. Send a payment

```
curl.exe -X POST http://127.0.0.1:3000/v1/evaluate -H "x-api-key: YOUR_KEY" -H "content-type: application/json" -d "{\"event_id\":\"e1\",\"user_id\":\"u1\",\"timestamp\":1700000000,\"amount\":42.5,\"device_id\":\"d1\",\"ip\":\"203.0.113.7\"}"
```

On Windows, use `curl.exe`, because plain `curl` in the VS Code terminal is a different command. `signup_time` and `city` are optional extra fields.

The answer contains the `event_id`, an `outcome` (`allow`, `review` or `block`), a `score`, and a list of `reasons`. Sending the same `event_id` again returns the same answer and is not counted twice.

Failed logins and password changes go to `/v1/account-events`:

```
{"user_id":"u1","timestamp":1700000000,"kind":"failed_login"}
```

`kind` is either `failed_login` or `password_changed`.

### 4. The analyst page

This needs `DATABASE_URL` to be set, so that cases exist.

```
cargo run -p server -- add-analyst alice analyst
```

The command asks for a password (12 to 128 characters). The role is `analyst` (can give verdicts) or `viewer` (read only). Then:

```
cd web
copy .env.local.example .env.local
```

Put the engine address and the same API key in `web/.env.local`. The key stays on the page's server and never reaches the browser. Then:

```
npm ci
npm run dev -- -p 3200
```

Open http://localhost:3200. If the engine runs on port 3000, keep the page on a different port such as this one.

### Docker (optional)

I could not run Docker on my own laptop, so I run Postgres and Garnet natively. The Docker files are included for anyone who prefers containers, and I have not run them myself:

- `docker-compose.yml` starts Postgres and Garnet. Set `POSTGRES_PASSWORD` and `GARNET_PASSWORD` in your shell first.
- `Dockerfile` builds the engine server. Pass `API_KEY`, `GARNET_URL` and `DATABASE_URL` when running it.

## API

Everything except `/health` needs the `x-api-key` header.

| Endpoint                      | Purpose                                                                   |
| ----------------------------- | ------------------------------------------------------------------------- |
| `GET /health`                 | Check that the server is alive                                            |
| `POST /v1/evaluate`           | Decide one payment                                                        |
| `POST /v1/account-events`     | Record a failed login or a password change                                |
| `POST /v1/auth/login`         | Analyst login, returns a session token                                    |
| `POST /v1/auth/logout`        | End a session                                                             |
| `GET /v1/auth/me`             | Show who is logged in                                                     |
| `GET /v1/cases`               | List open cases (analyst login also needed)                               |
| `POST /v1/cases/{id}/verdict` | Give a verdict, `fraud`, `false_alarm` or `unblock` (analyst role needed) |

Request bodies are limited to 4 KB, each request gets 2 seconds, and at most 1,024 run at once. If Garnet is down, the API answers 503 so that the payment system can decide whether to approve or decline, because the engine should not guess without its state.

## Tests

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The tests that need a running Garnet are marked as ignored. Run them with `GARNET_URL` set and `cargo test -p store -- --ignored`.

`web/tests/e2e.js` is a browser test (Playwright) that logs in, works through cases and tries a forged request and script payloads. It writes test data, so it must only be run against a throwaway database. The file lists the environment variables it needs, and it refuses to run if the database already has open cases.

GitHub Actions (`.github/workflows/ci.yml`) runs the format check, clippy and the tests, and then builds the analyst page on every push.

## Test data

| Source                                                                               | What I use it for                                                                                                  |
| ------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------ |
| My generator (`tools generate`)                                                      | 40,000 honest users and nine kinds of planted attacks, with a fixed seed so the results can be recreated           |
| Dataset 1, the "Fraud ecommerce" data on Kaggle (151,112 payments, 9.36% fraud)      | Fraud labels, shared devices and IP addresses, and the gap since signup. Apache 2.0 license.                       |
| Dataset 2, "Bank Transaction Dataset for Fraud Detection" on Kaggle (2,512 payments) | Honest behavior only, because it has no fraud labels. **License: check its Kaggle page, I could not confirm one.** |

Both datasets are probably synthetic, so the results show that the engine finds these patterns and are not a real world accuracy score. The raw files are not in this repository (the `data/` folder is ignored). Download them separately, then:

```
tools ds1 data\Fraud_Data.csv data\ds1.jsonl
tools ds2 data\<bank csv> data\ds2.jsonl
```

The converters check every row (ids, amounts, IP addresses, dates) and count the rows they refuse, instead of passing bad data on. More detail is in [`docs/dataset.md`](docs/dataset.md).

## Project layout

```
fraud-engine/
  crates/
    engine/   rules, scoring, types (no network or disk)
    store/    storage trait: in memory, Garnet and Postgres versions
    server/   axum API, login, cases, the analyst command line
    tools/    generator, dataset converters, replay report, HTTP load test
  web/        Next.js analyst page
  config/     rule weights and thresholds
  docs/       design.md, dataset.md, security-log.md
  data/       raw datasets (not committed)
```

## Security

I kept a log during the build covering what is handled and what is not: [`docs/security-log.md`](docs/security-log.md). In short:

- Handled: an API key on every request, hashed analyst passwords (Argon2id), roles checked on every request, session tokens stored only as hashes, parameterized SQL, input and size limits, protection against forged requests and script injection on the analyst page, and the engine key never reaching the browser.
- Dependencies: `npm audit --omit=dev` reports 0 vulnerabilities and `cargo audit` reports none. Neither check runs in CI yet.
- **Not ready for the internet as it is.** It needs HTTPS, per client rate limiting and login lockout, a database user with fewer rights, and Garnet persistence (blocks exist only in memory otherwise).

## Limits and what I would do next

- There is no machine learning scorer yet. It is the next large piece.
- The rules can see little in data where each user has one payment (dataset 1).
- The generator results are the least convincing numbers here, because the attacks and the honest users are my own invention.
- The load numbers were measured with Postgres off, and the fixed rate latency is inflated by the Windows timer.
- An unblock lifts the account, device and IP blocks together, so it also lifts a block that came from a confirmed fraud case on another account sharing that device. The "linked to a blocked account" marker stays for up to 7 days and adds 30 points, which never blocks by itself.
- Only one engine process is supported, because the locks live inside the process.
- The rule weights are set by hand. I did not tune them from verdicts, because analysts only label what the engine flagged, and missed fraud is never labeled.
