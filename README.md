# Fraud detection engine

A payment fraud detector written in Rust. A payment system sends it each transaction, and it answers within milliseconds with **allow**, **review** or **block**, plus the reasons. Flagged payments land on a small web page where an analyst marks each one as _fraud_ or a _false alarm_, and that answer changes how the engine treats that account, device and IP from then on.

I built it to learn Rust properly on a higher scale, develop a CLI in the process, and to have something real to show for, so every design choice is written down with the options I rejected (see [`docs/design.md`](docs/design.md)). I also tried to be honest about what the numbers do and don't prove. That part is in [How well does it work?](#how-well-does-it-work).

[![CI](https://github.com/Stray3rdBorn/messaging-app/actions/workflows/ci.yml/badge.svg)](https://github.com/Stray3rdBorn/Fraud-Detection-Engine-Rust/actions/workflows/ci.yml)
[![License: Apache 2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)

## What's in here

- **Nine rules** that each add points to a risk score. Under 40 is allowed, 40 to 79 goes to review, 80 and up is blocked.
- **A REST API** built with axum. Payments go to `POST /v1/evaluate`, logins and password changes to `POST /v1/account-events`.
- **State in Garnet** (Microsoft's Redis compatible server) for per user, device and IP history. **Postgres** keeps every decision, case and verdict.
- **An analyst page** in Next.js with login, roles, and Fraud and False alarm buttons.
- **Tools**: a fake data generator, converters for two public datasets, a replay that scores the engine, and an HTTP load tester.
- **Tests and CI**: unit tests, a browser test for the analyst page, and a GitHub Actions workflow.

## Not done yet

- **The machine learning scorer.** The design includes one (train in Python, export to ONNX, load with `ort`), but it isn't built. Right now the engine is rules only, so nothing in this README measures a model.
- Things I left out on purpose, listed in [Limits](#limits-and-what-id-do-next).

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

The engine itself (`crates/engine`) never touches the network or the disk. It gets state in and hands new state and a decision out, which is why the rules are easy to test and why a replay can run them without any database.

A decision costs two calls to Garnet, one read and one write. The decision is written to Postgres afterwards in the background, so a slow database never slows a payment down.

Every review or block opens a case. A _fraud_ verdict blocks the account, device and IP for 30 days. A _false alarm_ lowers that account's score by 30 for 7 days, but it never lifts a block.

## The nine rules

Defaults live in [`config/engine.toml`](config/engine.toml), and every number below can be changed there.

| Rule              | What it looks at                                                                                    | Points                                                     |
| ----------------- | --------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| Blocklist         | Device, IP or account that was blocked by an analyst or seeded                                      | 100                                                        |
| Linked accounts   | Several accounts on one device (strong) or one IP (weak) within 7 days, extra if one is blocked     | up to 60 per device, 20 per IP, 30 more for a blocked link |
| Impossible travel | A new city that would need over 900 km/h and more than 100 km                                       | 60                                                         |
| Account takeover  | Failed logins, a recent password change, a new device and a big amount together, needs at least two | 30 plus 15 per extra signal                                |
| User velocity     | More than 5 payments in an hour by one user                                                         | 4 per extra, up to 40                                      |
| Entity velocity   | Lots of payments from one device (over 10 an hour) or one IP (over 20), whoever the accounts are    | up to 30 and 15                                            |
| Amount anomaly    | An amount far above that user's own average                                                         | up to 40                                                   |
| Account age       | A payment very soon after signup, within an hour                                                    | up to 40                                                   |
| New device        | A device that user hasn't used before, worse for a large amount                                     | 20 plus 20                                                 |

Each rule that fires adds a short reason like `impossible travel: ...`, so you can see why a payment was flagged.

## How well does it work?

I score the engine by replaying files of labeled payments through it. The labels are never shown to the engine, they're only used afterwards to count. All numbers below come from `tools replay` on my laptop (specs in the next section).

### Detection

| Data                                              | Honest payments flagged | What it caught                                                                             |
| ------------------------------------------------- | ----------------------- | ------------------------------------------------------------------------------------------ |
| My generator, 428,840 honest payments             | 0.01%                   | All 3,200 planted attack cases (a case counts as caught if any of its payments is flagged) |
| Dataset 1 (e-commerce, 151,112 payments)          | 0.04%                   | 100% of fraud made within a second of signup, but only 0.1% of the rest of its fraud       |
| Dataset 2 (bank, 2,512 payments, no fraud labels) | 8.68% (2.39% blocked)   | Nothing to measure, honest side only                                                       |

Here's how to read that:

- **The generator numbers are the flattering ones.** I wrote both the attacks and the rules, so catching them proves the rules do what I designed, not that they catch real fraud. My fake honest users are also very regular, so the 0.01% false alarm rate is too good to be true.
- **Dataset 1 shows a real weakness.** Every user appears exactly once, so only three rules (account age, linked accounts, entity velocity) can run on it, and most of its fraud has nothing those rules can see. The fraud with a one second gap between signup and purchase is trivial to catch, so I report the numbers with and without those rows.
- **Dataset 2 shows a false alarm problem.** Almost every payment there is "from a new device" because each account has so few payments. The new device rule fires on 2,005 of the 2,512 payments, which is where most of those 8.68% come from. That rule needs a smarter treatment of accounts with little history.
- **Every rule is exercised.** The report ends with a coverage table, and a test fails if any of the nine rules never fires on a labeled attack.

Reproduce it:

```
cargo run --release -p tools -- generate data\g.jsonl
cargo run --release -p tools -- replay data\g.jsonl data\ds1.jsonl data\ds2.jsonl
cargo run --release -p tools -- replay data\ds1.jsonl --exclude ds1_instant_fraud
```

The report also has a threshold sweep (honest and attack payments flagged at score 20, 40, 60, 80, 100, 120) so you can see the trade-off instead of one cherry picked threshold.

### Speed

**The machine:** Acer Aspire 3 (A315-24P) laptop, AMD Ryzen 3 7320U (4 cores, 8 threads, 2.4 GHz base, up to 4.1 GHz boost, 15 W), 8 GB LPDDR5, Windows. It's a budget laptop, and the load client, engine and Garnet all ran on it at the same time.

| What                                                                                   | Result                                                                                                |
| -------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| The engine alone, replaying 467,340 payments on one thread                             | about 208,000 payments per second, median 1.0 µs, p99 3.5 µs                                          |
| Through the full HTTP API, as fast as it could go (3,000,000 requests, 64 connections) | **18,945 requests per second**, median 2.43 ms, p95 8.59 ms, p99 17.58 ms, slowest 136 ms, 0 failures |
| Through the HTTP API at a fixed 3,000 per second (300,000 requests, 100 s)             | held 3,000 per second, 0 failures, median 7.82 ms, p99 16.80 ms                                       |

p99 means 99 out of 100 requests were faster than that.

How I tested HTTP, so you know what you're looking at:

- Garnet ran on the same laptop, with Postgres off (`DATABASE_URL=off`), so these numbers don't include writing decisions to the database.
- The 3 million requests are the generated file played about 6 times. Each later pass gets new user, device and event ids and times 40 days later, so the engine sees fresh events. IP addresses are reused, so shared IP counters grow bigger than in real traffic.
- The fast run sends as quickly as the engine answers, so the latency there includes waiting in line behind 63 other requests. It shows the top speed, not what one lonely request costs.
- The fixed rate run is meant to show honest latency, but on Windows sleeping is only accurate to roughly 15 ms, so its latency is probably inflated. Treat its median as an upper bound.
- My original target was 5,000 payments per second. The top speed run is almost four times that, but I never ran a fixed 5,000 per second test, so I can't claim a latency figure at exactly that rate.

Numbers depend on the machine, so run it on yours:

```
tools load data\g.jsonl --events 3000000 --connections 64
tools load data\g.jsonl --events 300000 --rate 3000 --connections 128
```

## Run it yourself

### You need

- Rust 1.85 or newer (the project uses the 2024 edition)
- Node 22 for the analyst page
- Optional but recommended: [Garnet](https://github.com/microsoft/garnet) (or any Redis compatible server) and Postgres. Without `GARNET_URL` the engine uses an in memory store that forgets everything on restart. Without `DATABASE_URL` there are no cases or analyst login.

### 1. Set the engine up

```
git clone <this repo>
cd fraud-engine
copy .env.example .env
```

Open `.env` and fill it in. Make an API key with at least 16 characters. A random one is best (VS Code terminal on Windows):

```
$b = New-Object byte[] 32; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($b); ($b | ForEach-Object { $_.ToString("x2") }) -join ""
```

On Linux or macOS, `openssl rand -hex 32` does the same.

| Setting              | What it does                                                                                                                                       |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| `API_KEY`            | Required. Every request except `/health` must send it in the `x-api-key` header.                                                                   |
| `GARNET_URL`         | Optional. For example `redis://:password@127.0.0.1:6380`. Leave out for the in memory store.                                                       |
| `DATABASE_URL`       | Optional. For example `postgres://user:password@127.0.0.1:5432/fraud`. Set it to `off` to switch the database off even when `.env` has an address. |
| `BIND_ADDR`          | Where to listen. Default `127.0.0.1:3000`.                                                                                                         |
| `ENGINE_CONFIG`      | Path to a rule settings file such as `config/engine.toml`. Default: built in values.                                                               |
| `CLOCK_SKEW_SECONDS` | How far a payment's timestamp may be from now. Default 300. `off` is only for replaying old test data, never for real traffic.                     |

Real environment variables win over `.env`. Garnet start command I use, as an example:

```
garnet-server --auth Password --password <your password> --bind 127.0.0.1 --port 6380
```

Create an empty Postgres database called `fraud` with a user that owns it. The engine makes its own tables.

### 2. Start the engine

```
cargo run --release -p server
```

The start up log tells you the state: which rule settings, `database: Postgres` or `off`, and `store: Garnet` or in memory.

### 3. Send it a payment

```
curl -X POST http://127.0.0.1:3000/v1/evaluate ^
  -H "x-api-key: YOUR_KEY" -H "content-type: application/json" ^
  -d "{\"event_id\":\"e1\",\"user_id\":\"u1\",\"timestamp\":1700000000,\"amount\":42.5,\"device_id\":\"d1\",\"ip\":\"203.0.113.7\"}"
```

On Windows use `curl.exe` (plain `curl` in the VS Code terminal is a different thing). `signup_time` and `city` are optional extra fields.

The answer has the `event_id`, an `outcome` (`allow`, `review` or `block`), a `score`, and a list of `reasons`. Sending the same `event_id` again returns the same answer and doesn't count twice.

Failed logins and password changes go to `/v1/account-events`:

```
{"user_id":"u1","timestamp":1700000000,"kind":"failed_login"}
```

`kind` is `failed_login` or `password_changed`.

### 4. The analyst page

Needs `DATABASE_URL` set so there are cases to look at.

```
cargo run -p server -- add-analyst alice analyst
```

That asks for a password (12 to 128 characters). The role is `analyst` (can give verdicts) or `viewer` (read only). Then:

```
cd web
copy .env.local.example .env.local
```

Put the engine address and the same API key in `web/.env.local`. The key stays on the page's server and never reaches the browser. Then:

```
npm ci
npm run dev -- -p 3200
```

Open http://localhost:3200. If your engine runs on port 3000, keep the page on another port like this one.

### Docker (optional)

I can't run Docker on my own laptop, so I run Postgres and Garnet natively and never used these. They're here for anyone who prefers containers, and I haven't run them myself:

- `docker-compose.yml` starts Postgres and Garnet. Set `POSTGRES_PASSWORD` and `GARNET_PASSWORD` in your shell first.
- `Dockerfile` builds the engine server. Pass `API_KEY`, `GARNET_URL` and `DATABASE_URL` when you run it.

## API

Everything except `/health` needs the `x-api-key` header.

| Endpoint                      | Purpose                                                    |
| ----------------------------- | ---------------------------------------------------------- |
| `GET /health`                 | Is it alive                                                |
| `POST /v1/evaluate`           | Decide one payment                                         |
| `POST /v1/account-events`     | Record a failed login or a password change                 |
| `POST /v1/auth/login`         | Analyst login, returns a session token                     |
| `POST /v1/auth/logout`        | End a session                                              |
| `GET /v1/auth/me`             | Who is logged in                                           |
| `GET /v1/cases`               | List open cases (analyst login needed too)                 |
| `POST /v1/cases/{id}/verdict` | Mark a case `fraud` or a false alarm (analyst role needed) |

Bodies are limited to 4 KB, each request gets 2 seconds, and at most 1,024 run at once. If Garnet is down the API answers 503 so the payment system can decide whether to approve or decline, since the engine shouldn't guess.

## Test it

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The tests that need a real Garnet are marked ignored. Run them with `GARNET_URL` set and `cargo test -p store -- --ignored`.

`web/tests/e2e.js` is a browser test (Playwright) that logs in, works through cases and tries a forged request and script payloads. It writes test data, so run it against a throwaway database only. The file explains which environment variables it needs, and it refuses to run if the database already has open cases.

GitHub Actions (`.github/workflows/ci.yml`) runs the format check, clippy and the tests, then builds the analyst page on every push.

## Test data

| Source                                                                               | What I use it for                                                                                  |
| ------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------- |
| My generator (`tools generate`)                                                      | 40,000 honest users plus eleven kinds of planted attacks, a fixed seed so results can be recreated |
| Dataset 1, the "Fraud ecommerce" data on Kaggle (151,112 payments, 9.36% fraud)      | Fraud labels, shared devices and IPs, signup gap. Apache 2.0 license.                              |
| Dataset 2, "Bank Transaction Dataset for Fraud Detection" on Kaggle (2,512 payments) | Honest behavior only, it has no fraud labels. Apache 2.0                                           |

Both datasets are probably synthetic, so results show the engine finds these patterns and aren't a real world accuracy score. The raw files are not in this repo (the `data/` folder is ignored). Download them yourself, then:

```
tools ds1 data\Fraud_Data.csv data\ds1.jsonl
tools ds2 data\<bank csv> data\ds2.jsonl
```

The converters check every row (ids, amounts, IPs, dates) and count the rows they refuse instead of passing bad data on. More in [`docs/dataset.md`](docs/dataset.md).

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

I kept a log while building, covering what's handled and what isn't: [`docs/security-log.md`](docs/security-log.md). Short version:

- Handled: API key on every request, hashed analyst passwords (Argon2id), roles on every request, session tokens stored only as hashes, parameterized SQL, input and size limits, protection against forged requests and script injection on the analyst page, and the engine key never reaching the browser.
- **Not ready for the internet as is.** It needs HTTPS, per client rate limiting and login lockout, a database user with fewer rights, and Garnet persistence (blocks are only in memory otherwise).

## Limits and what I'd do next

- No machine learning scorer yet. That's the next big piece.
- The rules can't see much in data where each user has one payment (dataset 1), and the new device rule creates too many false alarms for accounts with little history (dataset 2).
- The generator's honest users are too regular and the attacks are ones I wrote, so the generator results are the least convincing numbers here.
- A _false alarm_ verdict doesn't unblock an account, there's no unblock button yet.
- One engine process only, because the locks live inside the process.
- Rules are weighted by hand. I didn't tune weights from the verdicts, because analysts only label what the engine flagged and missed fraud never gets labeled.
