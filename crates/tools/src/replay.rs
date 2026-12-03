// the engine and the types it works with.
use engine::{
    AccountEvent, Config, Engine, Entities, EntityState, Outcome, TransactionEvent, UserState,
};
// reading lines of JSON.
use serde::Deserialize;
// the state of the replay, one entry per user, device and IP address.
use std::{collections::HashMap, io::BufRead, time::Instant};

// the nine rules, in the order the report prints them.
pub const RULES: [&str; 9] = [
    "blocklist",
    "linked accounts",
    "impossible travel",
    "account takeover",
    "user velocity",
    "entity velocity",
    "amount anomaly",
    "account age",
    "new device",
];

// one line of a JSON Lines file as the replay reads it.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Input {
    // an entry on the blocklist before the replay starts.
    SeedBlock {
        entity: String,
        id: String,
    },
    // a payment with its label and case, the replay never looks at the label when deciding.
    Transaction {
        label: String,
        #[serde(default)]
        case: Option<String>,
        event: TransactionEvent,
    },
    // a failed login or password change.
    Account {
        event: AccountEvent,
    },
}

// what the engine answered for one payment.
pub struct Record {
    // the answer key of the payment.
    pub label: String,
    // the attack case of the payment, if it belongs to one.
    pub case: Option<String>,
    // the score.
    pub score: u32,
    // allow, review or block.
    pub outcome: Outcome,
    // the rules that fired.
    pub rules: Vec<&'static str>,
    // nanoseconds the engine needed to decide, without any file or map work.
    pub nanos: u64,
        // the amount of the payment for baselines of the report.
    pub amount: f64,
    // payments of this user in the last hour including this one for baselines of the report.
    pub hourly: u32,
}

// every record of one replay and the time the whole replay loop needed.
pub struct Replay {
    // one record per payment, in time order.
    pub records: Vec<Record>,
    // seconds for the whole loop, the engine plus the state lookups.
    pub seconds: f64,
}

// the rule behind a reason text, the reasons all start with the name of their rule.
fn rule_of(reason: &str) -> Option<&'static str> {
    // the cold start note of the amount rule is not an anomaly, it only lifts the score a little.
    if reason.starts_with("amount:") && reason.contains("not enough history") {
        // not one of the nine checks.
        return None;
    }
    // match the start of the text, longer names first so "entity velocity" is not taken for "velocity".
    [
        ("blocklist:", "blocklist"),
        ("linked accounts:", "linked accounts"),
        ("impossible travel:", "impossible travel"),
        ("account takeover signals:", "account takeover"),
        ("entity velocity:", "entity velocity"),
        ("velocity:", "user velocity"),
        ("amount:", "amount anomaly"),
        ("account age:", "account age"),
        ("new device", "new device"),
    ]
    .iter()
    .find(|(start, _)| reason.starts_with(start))
    .map(|(_, rule)| *rule)
}

// replays a whole file through a fresh engine with fresh state.
pub fn replay(reader: impl BufRead) -> Result<Replay, String> {
    // read and parse every line first, so file reading is not part of the timing.
    let mut inputs = Vec::new();
    // go through the lines, numbered from 1.
    for (index, line) in reader.lines().enumerate() {
        // a read error stops the replay.
        let line = line.map_err(|e| format!("cannot read line {}: {e}", index + 1))?;
        // empty lines are skipped.
        if line.trim().is_empty() {
            continue;
        }
        // a line that does not parse stops the replay, the file is made by this tool.
        let input: Input =
            serde_json::from_str(&line).map_err(|e| format!("line {}: {e}", index + 1))?;
        // keep it.
        inputs.push(input);
    }
    // the engine with the default settings, the same ones as config/engine.toml.
    let engine = Engine::new(Config::default());
    // what is remembered about users, devices and IP addresses.
    let mut users: HashMap<String, UserState> = HashMap::new();
    // devices.
    let mut devices: HashMap<String, EntityState> = HashMap::new();
    // IP addresses.
    let mut ips: HashMap<String, EntityState> = HashMap::new();
    // the answers.
    let mut records = Vec::new();
    // the clock for the whole loop.
    let started = Instant::now();
    // go through everything in order.
    for input in inputs {
        // each kind of line does something different.
        match input {
            // blocklist entries are blocked until the end of time.
            Input::SeedBlock { entity, id } => match entity.as_str() {
                // a blocked account.
                "user" => users.entry(id).or_default().blocked_until = Some(i64::MAX),
                // a blocked device.
                "device" => devices.entry(id).or_default().blocked_until = Some(i64::MAX),
                // a blocked IP.
                _ => ips.entry(id).or_default().blocked_until = Some(i64::MAX),
            },
            // activity changes the state of the account only.
            Input::Account { event } => users
                .entry(event.user_id.clone())
                .or_default()
                .record_account(&event),
            // a payment is decided and the new state is kept.
            Input::Transaction { label, case, event } => {
                // what is known now.
                let state = users.get(&event.user_id).cloned().unwrap_or_default();
                // the device and the IP.
                let entities = Entities {
                    device: devices.get(&event.device_id).cloned().unwrap_or_default(),
                    ip: ips.get(&event.ip).cloned().unwrap_or_default(),
                };
                // the clock for this decision alone.
                let one = Instant::now();
                // the decision.
                let (decision, state, entities) = engine.evaluate(&event, &state, &entities);
                // how long it took.
                let nanos = one.elapsed().as_nanos() as u64;
                                // payments of this user in the last hour, this one included.
                let hourly = state.velocity.count(event.timestamp);
                // keep the new state.
                users.insert(event.user_id.clone(), state);
                // keep the device.
                devices.insert(event.device_id.clone(), entities.device);
                // keep the IP.
                ips.insert(event.ip.clone(), entities.ip);
                // keep the answer.
                records.push(Record {
                    label,
                    case,
                    score: decision.score,
                    outcome: decision.outcome,
                    rules: decision.reasons.iter().filter_map(|r| rule_of(r)).collect(),
                    nanos,
                                        amount: event.amount,
                    hourly,
                });
            }
        }
    }
    // done.
    Ok(Replay {
        records,
        seconds: started.elapsed().as_secs_f64(),
    })
}

// tests for the replay.
#[cfg(test)]
mod tests {
    // everything above.
    use super::*;

    // every reason text maps to its rule.
    #[test]
    fn reasons_map_to_rules() {
        // each of the nine rules.
        assert_eq!(rule_of("blocklist: device blocked"), Some("blocklist"));
        assert_eq!(
            rule_of("linked accounts: 2 on this device, 1 on this IP"),
            Some("linked accounts")
        );
        assert_eq!(
            rule_of("impossible travel: 900 km in 600 seconds"),
            Some("impossible travel")
        );
        assert_eq!(
            rule_of("account takeover signals: failed logins"),
            Some("account takeover")
        );
        assert_eq!(
            rule_of("velocity: 15 transactions in the last hour"),
            Some("user velocity")
        );
        assert_eq!(
            rule_of("entity velocity: 30 on this device, 30 on this IP in the last hour"),
            Some("entity velocity")
        );
        assert_eq!(
            rule_of("amount: 9.0 spreads above this user's average"),
            Some("amount anomaly")
        );
        assert_eq!(rule_of("account age: 3 seconds old"), Some("account age"));
        assert_eq!(
            rule_of("new device used with a large amount"),
            Some("new device")
        );
        assert_eq!(rule_of("new device"), Some("new device"));
        // the cold start note and the allowlist note are not rules.
        assert_eq!(rule_of("amount: not enough history for this user"), None);
        assert_eq!(
            rule_of("allowlist: cleared by an analyst earlier (-30)"),
            None
        );
    }

    // a blocked account is blocked and a normal payment is allowed.
    #[test]
    fn blocklist_entries_are_applied() {
        // a blocked account and two payments, one from it and one from a normal account.
        let text = r#"{"kind":"seed_block","entity":"user","id":"bad"}
{"kind":"transaction","label":"blocklist","case":"c1","event":{"event_id":"1","user_id":"bad","timestamp":1700000000,"amount":10.0,"device_id":"d1","ip":"10.0.0.1","signup_time":1600000000,"city":null}}
{"kind":"transaction","label":"honest","event":{"event_id":"2","user_id":"good","timestamp":1700000100,"amount":10.0,"device_id":"d2","ip":"10.0.0.2","signup_time":1600000000,"city":null}}
"#;
        // replay.
        let result = replay(text.as_bytes()).unwrap();
        // two answers.
        assert_eq!(result.records.len(), 2);
        // the blocked account is blocked by the blocklist rule and keeps its case.
        assert!(
            result.records[0].outcome == Outcome::Block && result.records[0].rules == ["blocklist"]
        );
        // the case is kept.
        assert_eq!(result.records[0].case.as_deref(), Some("c1"));
        // the normal account is allowed.
        assert!(result.records[1].outcome == Outcome::Allow);
        // a broken line stops the replay with its number.
        assert!(
            replay("not json".as_bytes())
                .err()
                .unwrap()
                .starts_with("line 1")
        );
    }
}
