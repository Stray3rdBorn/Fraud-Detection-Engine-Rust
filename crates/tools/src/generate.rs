// the event types of the engine and the city table with its distance formula.
use engine::{AccountEvent, AccountEventKind, TransactionEvent, cities, distance_km};
// lets the lines be written as JSON.
use serde::Serialize;
// the seeded random numbers.
use crate::rng::Rng;
// ordered map, so the summary always prints in the same order.
use std::collections::BTreeMap;

// first second of the generated timeline, a fixed point so every run is the same.
const START: i64 = 1_700_000_000;
// seconds in one day.
const DAY: i64 = 86_400;
// length of the timeline in days.
const DAYS: i64 = 30;
// last second of the timeline.
const END: i64 = START + DAYS * DAY;
// the first 70% of the timeline builds history and the blocklist, the last 30% holds every attack.
const TEST_START: i64 = START + 21 * DAY;
// honest events every user has before any attack, so baselines exist.
const WARM_UP_EVENTS: u64 = 10;
// transactions in one burst.
const BURST_SIZE: i64 = 15;
// accounts in one ring.
const RING_SIZE: u64 = 10;
// transactions each ring account makes.
const RING_EVENTS: i64 = 4;
// entries in the blocklist, the ones no attack uses are decoys.
const BLOCKLIST_SIZE: u64 = 2_000;

// what to generate.
pub struct Settings {
    // the same seed always gives the same file.
    pub seed: u64,
    // honest users, each with about 10 events.
    pub users: u64,
    // cases of each attack type.
    pub attacks: u64,
}

// one line of the output file.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Line {
    // a device, IP or account that is on the blocklist before the replay starts.
    SeedBlock {
        entity: &'static str,
        id: String,
    },
    // a payment with the answer key.
    Transaction {
        label: &'static str,
        event: TransactionEvent,
    },
    // a failed login or password change with the answer key.
    Account {
        label: &'static str,
        event: AccountEvent,
    },
}

impl Line {
    // the time used for sorting, blocklist entries come first.
    pub fn time(&self) -> i64 {
        // each kind of line keeps its time in a different place.
        match self {
            // before everything else.
            Line::SeedBlock { .. } => i64::MIN,
            // the time of the payment.
            Line::Transaction { event, .. } => event.timestamp,
            // the time of the activity.
            Line::Account { event, .. } => event.timestamp,
        }
    }

    // the answer key, honest or the name of the attack.
    pub fn label(&self) -> &'static str {
        // each kind of line keeps its label in a different place.
        match self {
            // blocklist entries have no answer key.
            Line::SeedBlock { .. } => "seed_block",
            // the label of the payment.
            Line::Transaction { label, .. } => label,
            // the label of the activity.
            Line::Account { label, .. } => label,
        }
    }
}

// a city name with latitude and longitude.
type City = (&'static str, f64, f64);

// a made up user with the habits that honest and attack events copy.
#[derive(Clone)]
struct Actor {
    // account id.
    user: String,
    // the usual device.
    device: String,
    // the usual IP address.
    ip: String,
    // the home city.
    city: &'static str,
    // the usual amount, honest amounts stay close to it.
    base: f64,
    // the time the account was created.
    signup: i64,
}

// builds an IP address from a number, each number gives a different address.
fn ip_from(n: u64) -> String {
    // the first part grows with the high bits so large numbers stay valid.
    format!(
        "{}.{}.{}.{}",
        10 + (n >> 24),
        (n >> 16) & 255,
        (n >> 8) & 255,
        n & 255
    )
}

// the coordinates of a city from the table.
fn position(name: &str) -> (f64, f64) {
    // find the city, every name used here comes from the table itself.
    let city = cities()
        .iter()
        .find(|c| c.0 == name)
        .expect("city in the table");
    // keep latitude and longitude.
    (city.1, city.2)
}

// holds the random numbers and everything produced so far.
struct Generator {
    // the random numbers.
    rng: Rng,
    // every line produced so far.
    lines: Vec<Line>,
    // how many transactions exist, used for unique event ids.
    events: u64,
    // how many actors exist, used for unique names and IP addresses.
    actors: u64,
    // cities of the United States.
    us: Vec<City>,
    // cities of Bangladesh.
    bd: Vec<City>,
}

impl Generator {
    // starts with nothing produced and the cities split by country.
    fn new(seed: u64) -> Self {
        // Bangladesh lies between these latitudes and longitudes, everything else in the table is American.
        let (bd, us) = cities()
            .iter()
            .partition(|c| (20.0..27.0).contains(&c.1) && (88.0..93.0).contains(&c.2));
        // the empty generator.
        Self {
            rng: Rng::new(seed),
            lines: Vec::new(),
            events: 0,
            actors: 0,
            us,
            bd,
        }
    }

    // makes a new user, 4 in 10 live in Bangladesh and the rest in the United States.
    fn actor(&mut self, prefix: &str) -> Actor {
        // a new number for the name and the IP address.
        self.actors += 1;
        // the number of this actor.
        let n = self.actors;
        // the country of the home city.
        let in_bangladesh = self.rng.chance(0.4);
        // a random city of that country.
        let city = if in_bangladesh {
            self.rng.pick(&self.bd)
        } else {
            self.rng.pick(&self.us)
        }
        .0;
        // the new user.
        Actor {
            user: format!("{prefix}-{n}"),
            device: format!("dev-{prefix}-{n}"),
            ip: ip_from(n),
            city,
            base: self.rng.float(20.0, 120.0),
            // the account is between 30 days and a year old.
            signup: START - self.rng.range(30 * DAY, 365 * DAY),
        }
    }

    // adds one payment made with the habits of the actor.
    fn tx(&mut self, label: &'static str, actor: &Actor, time: i64, amount: f64) {
        // a new event number.
        self.events += 1;
        // the payment as the engine receives it.
        let event = TransactionEvent {
            event_id: format!("e{}", self.events),
            user_id: actor.user.clone(),
            timestamp: time,
            amount,
            device_id: actor.device.clone(),
            ip: actor.ip.clone(),
            signup_time: Some(actor.signup),
            city: Some(actor.city.to_string()),
        };
        // keep it with its label.
        self.lines.push(Line::Transaction { label, event });
    }

    // adds one failed login or password change.
    fn account(&mut self, label: &'static str, actor: &Actor, time: i64, kind: AccountEventKind) {
        // the activity as the engine receives it.
        let event = AccountEvent {
            user_id: actor.user.clone(),
            timestamp: time,
            kind,
        };
        // keep it with its label.
        self.lines.push(Line::Account { label, event });
    }

    // adds an entry to the blocklist.
    fn seed_block(&mut self, entity: &'static str, id: String) {
        // keep it.
        self.lines.push(Line::SeedBlock { entity, id });
    }

    // an amount close to the usual one of the actor.
    fn usual_amount(&mut self, actor: &Actor) -> f64 {
        // between 70% and 130% of the usual amount.
        actor.base * self.rng.float(0.7, 1.3)
    }

    // adds honest payments at random times between two points of the timeline.
    fn history(&mut self, actor: &Actor, count: u64, from: i64, to: i64) {
        // one payment per round.
        for _ in 0..count {
            // a random time.
            let time = self.rng.range(from, to);
            // a usual amount.
            let amount = self.usual_amount(actor);
            // the payment.
            self.tx("honest", actor, time, amount);
        }
    }

    // a new user with enough honest history for the baselines, all of it before the test period.
    fn victim(&mut self, prefix: &str) -> Actor {
        // the user.
        let actor = self.actor(prefix);
        // the history ends a day before the test period.
        self.history(&actor, WARM_UP_EVENTS, START, TEST_START - DAY);
        // the user with history.
        actor
    }

    // a random time inside the test period, leaving a day for the attack to play out.
    fn attack_time(&mut self) -> i64 {
        // the last 30% of the timeline.
        self.rng.range(TEST_START, END - DAY)
    }

    // a copy of the actor that uses another device.
    fn on_device(actor: &Actor, device: String) -> Actor {
        // everything else stays the same.
        Actor {
            device,
            ..actor.clone()
        }
    }

    // honest users, spread over the whole timeline.
    fn honest(&mut self, users: u64) {
        // one user per round.
        for _ in 0..users {
            // the user.
            let actor = self.actor("u");
            // about 10 payments over the whole timeline.
            self.history(&actor, WARM_UP_EVENTS, START, END);
        }
    }

    // velocity abuse, many payments in a few minutes from one user.
    fn bursts(&mut self, count: u64) {
        // one burst per round.
        for _ in 0..count {
            // the user and the start of the burst.
            let actor = self.victim("burst");
            // when the burst starts.
            let start = self.attack_time();
            // a payment every 20 seconds.
            for i in 0..BURST_SIZE {
                // a usual amount, only the speed is strange.
                let amount = self.usual_amount(&actor);
                // the payment.
                self.tx("velocity", &actor, start + i * 20, amount);
            }
        }
    }

    // amount anomaly, one payment far above the usual amount.
    fn large_amounts(&mut self, count: u64) {
        // one payment per round.
        for _ in 0..count {
            // the user.
            let actor = self.victim("large");
            // when it happens.
            let time = self.attack_time();
            // 15 to 25 times the usual amount.
            let amount = actor.base * self.rng.float(15.0, 25.0);
            // the payment.
            self.tx("amount", &actor, time, amount);
        }
    }

    // impossible travel, a payment at home and ten minutes later one in a city far away.
    fn travel(&mut self, count: u64) {
        // one pair per round.
        for _ in 0..count {
            // the user.
            let actor = self.victim("travel");
            // when the first payment happens.
            let time = self.attack_time();
            // the home position.
            let home = position(actor.city);
            // pick cities until one is more than 300 km away, too far for ten minutes.
            let far = loop {
                // a random city.
                let city = *self.rng.pick(cities());
                // far enough.
                if distance_km(home, (city.1, city.2)) > 300.0 {
                    // use it.
                    break city.0;
                }
            };
            // the honest payment at home.
            let amount = self.usual_amount(&actor);
            // the payment.
            self.tx("honest", &actor, time, amount);
            // the same user, device and IP, but another city.
            let away = Actor {
                city: far,
                ..actor.clone()
            };
            // a usual amount.
            let amount = self.usual_amount(&away);
            // the payment ten minutes later.
            self.tx("travel", &away, time + 600, amount);
        }
    }

    // new device risk, a larger payment from a device the user never used.
    fn new_devices(&mut self, count: u64) {
        // one payment per round.
        for _ in 0..count {
            // the user.
            let actor = self.victim("newdev");
            // when it happens.
            let time = self.attack_time();
            // a device the user never used.
            let other = Self::on_device(&actor, format!("{}-new", actor.device));
            // 4 to 6 times the usual amount.
            let amount = actor.base * self.rng.float(4.0, 6.0);
            // the payment.
            self.tx("new_device", &other, time, amount);
        }
    }

    // account takeover, failed logins, a password change, then a large payment from a new device.
    fn takeovers(&mut self, count: u64) {
        // one sequence per round.
        for _ in 0..count {
            // the user.
            let actor = self.victim("takeover");
            // when it starts.
            let start = self.attack_time();
            // three failed logins half a minute apart.
            for i in 0..3 {
                // the activity.
                self.account(
                    "takeover",
                    &actor,
                    start + i * 30,
                    AccountEventKind::FailedLogin,
                );
            }
            // the password changes three minutes in.
            self.account(
                "takeover",
                &actor,
                start + 180,
                AccountEventKind::PasswordChanged,
            );
            // the attacker's own device.
            let other = Self::on_device(&actor, format!("{}-attacker", actor.device));
            // 6 to 10 times the usual amount.
            let amount = actor.base * self.rng.float(6.0, 10.0);
            // the payment ten minutes in.
            self.tx("takeover", &other, start + 600, amount);
        }
    }

    // blocklist hits, a payment from a blocked device, IP or account, plus decoy entries nobody uses.
    fn blocklist(&mut self, count: u64) {
        // one payment per round.
        for k in 0..count {
            // a blocked account is blocked from the start, so it gets no honest history, the other two kinds do.
            let actor = if k % 3 == 2 {
                self.actor("blocked")
            } else {
                self.victim("blocked")
            };
            // when it happens.
            let time = self.attack_time();
            // the three kinds of entry take turns.
            let used = match k % 3 {
                // a blocked device.
                0 => {
                    // the device id.
                    let device = format!("bad-dev-{k}");
                    // put it on the blocklist.
                    self.seed_block("device", device.clone());
                    // the user pays from it.
                    Self::on_device(&actor, device)
                }
                // a blocked IP.
                1 => {
                    // the address, from a range no actor uses.
                    let ip = ip_from((1 << 24) + k);
                    // put it on the blocklist.
                    self.seed_block("ip", ip.clone());
                    // the user pays from it.
                    Actor {
                        ip,
                        ..actor.clone()
                    }
                }
                // a blocked account.
                _ => {
                    // put it on the blocklist.
                    self.seed_block("user", actor.user.clone());
                    // the user pays as usual.
                    actor.clone()
                }
            };
            // a usual amount, only the blocklist entry is strange.
            let amount = self.usual_amount(&used);
            // the payment.
            self.tx("blocklist", &used, time, amount);
        }
        // entries that no payment uses, so the list has its full size.
        for i in 0..BLOCKLIST_SIZE.saturating_sub(count) {
            // a device that never appears.
            self.seed_block("device", format!("decoy-dev-{i}"));
        }
    }

    // linked accounts, ten accounts that share one device, the first of them already blocked.
    fn rings(&mut self, count: u64) {
        // one ring per round.
        for r in 0..count {
            // the shared device.
            let shared = format!("ring-dev-{r}");
            // when the ring becomes active.
            let start = self.attack_time();
            // one account per round.
            for m in 0..RING_SIZE {
                // a new account that uses the shared device and is a few days old.
                let mut actor = self.actor("ring");
                // the shared device replaces its own.
                actor.device = shared.clone();
                // a young account.
                actor.signup = start - self.rng.range(DAY, 3 * DAY);
                // the first account is the known bad one.
                let label = if m == 0 {
                    // blocked before the replay starts.
                    self.seed_block("user", actor.user.clone());
                    // its own payments are caught by the blocklist, so they get their own label.
                    "ring_seed"
                } else {
                    // the accounts that the ring rule must find.
                    "ring"
                };
                // a few payments an hour apart, each account starting a minute after the previous one.
                for e in 0..RING_EVENTS {
                    // a usual amount.
                    let amount = self.usual_amount(&actor);
                    // the payment.
                    self.tx(label, &actor, start + e * 3600 + m as i64 * 60, amount);
                }
            }
        }
    }
}

// builds the whole data set, sorted by time with the blocklist first.
pub fn generate(settings: &Settings) -> Vec<Line> {
    // the generator.
    let mut g = Generator::new(settings.seed);
    // honest background.
    g.honest(settings.users);
    // every attack type.
    g.bursts(settings.attacks);
    // large amounts.
    g.large_amounts(settings.attacks);
    // impossible travel.
    g.travel(settings.attacks);
    // new devices.
    g.new_devices(settings.attacks);
    // takeovers.
    g.takeovers(settings.attacks);
    // blocklist hits.
    g.blocklist(settings.attacks);
    // two rings for every five of the others, 200 rings at the default of 500.
    g.rings(settings.attacks * 2 / 5);
    // oldest first, equal times keep the order they were made in.
    g.lines.sort_by_key(Line::time);
    // done.
    g.lines
}

// how many lines each label has.
pub fn summary(lines: &[Line]) -> BTreeMap<&'static str, usize> {
    // the counts.
    let mut counts = BTreeMap::new();
    // count every line under its label.
    for line in lines {
        // add one.
        *counts.entry(line.label()).or_insert(0) += 1;
    }
    // done.
    counts
}

// tests for the generator.
#[cfg(test)]
mod tests {
    // everything above, plus the engine pieces needed to replay the data.
    use super::*;
    use engine::{Config, Engine, Entities, EntityState, Outcome, UserState};
    use std::collections::HashMap;

    // a small data set that is quick to build.
    fn small() -> Settings {
        // 50 honest users and 10 cases of each attack.
        Settings {
            seed: 7,
            users: 50,
            attacks: 10,
        }
    }

    // the whole data set as text, one JSON object per line.
    fn dump(lines: &[Line]) -> String {
        // write each line as JSON and join them.
        lines
            .iter()
            .map(|line| serde_json::to_string(line).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    }

    // how many payments carry the label.
    fn payments(lines: &[Line], wanted: &str) -> usize {
        // count the payments with this label.
        lines
            .iter()
            .filter(|l| matches!(l, Line::Transaction { label, .. } if *label == wanted))
            .count()
    }

    // the same seed gives the same file and another seed gives another file.
    #[test]
    fn the_seed_decides_the_output() {
        // two runs with the same seed are identical.
        assert_eq!(dump(&generate(&small())), dump(&generate(&small())));
        // another seed changes the data.
        let other = Settings { seed: 8, ..small() };
        // the files differ.
        assert_ne!(dump(&generate(&small())), dump(&generate(&other)));
    }

    // lines are in time order and the blocklist entries come before everything.
    #[test]
    fn lines_are_sorted_with_the_blocklist_first() {
        // the data.
        let lines = generate(&small());
        // times never go down.
        assert!(
            lines
                .windows(2)
                .all(|pair| pair[0].time() <= pair[1].time())
        );
        // the first line is a blocklist entry.
        assert!(matches!(lines[0], Line::SeedBlock { .. }));
    }

    // the counts follow the settings.
    #[test]
    fn counts_follow_the_settings() {
        // the data.
        let lines = generate(&small());
        // bursts of 15.
        assert_eq!(payments(&lines, "velocity"), 150);
        // one payment per case.
        for label in ["amount", "travel", "new_device", "takeover", "blocklist"] {
            // ten cases.
            assert_eq!(payments(&lines, label), 10, "{label}");
        }
        // 10 cases give 4 rings of 10 accounts with 4 payments each, 4 of the accounts are the seeds.
        assert_eq!(
            payments(&lines, "ring") + payments(&lines, "ring_seed"),
            160
        );
        // the seed accounts.
        assert_eq!(payments(&lines, "ring_seed"), 16);
        // the blocklist has 2000 entries, plus one for each ring seed account.
        assert_eq!(summary(&lines)["seed_block"], 2_000 + 4);
        // 3 failed logins and 1 password change per takeover, plus the payment already counted above.
        assert_eq!(summary(&lines)["takeover"], 10 * 5);
    }

    // every attack happens in the last 30% of the timeline and every id fits the server limits.
    #[test]
    fn attacks_come_late_and_ids_are_valid() {
        // the data.
        let lines = generate(&small());
        // look at every payment.
        for line in &lines {
            // only payments are checked here.
            if let Line::Transaction { label, event } = line {
                // attacks are in the test period.
                if *label != "honest" {
                    // check the time.
                    assert!(event.timestamp >= TEST_START, "{label}");
                }
                // the server accepts ids up to 128 characters.
                assert!(event.user_id.len() <= 128 && event.device_id.len() <= 128);
            }
        }
    }

    // plays the data through the engine the way the server would and returns total and flagged payments per label.
    fn replay(lines: &[Line]) -> BTreeMap<&'static str, (usize, usize)> {
        // the engine with default settings.
        let engine = Engine::new(Config::default());
        // what is remembered about users, devices and IP addresses.
        let mut users: HashMap<String, UserState> = HashMap::new();
        // devices.
        let mut devices: HashMap<String, EntityState> = HashMap::new();
        // IP addresses.
        let mut ips: HashMap<String, EntityState> = HashMap::new();
        // the result.
        let mut result = BTreeMap::new();
        // go through everything in order.
        for line in lines {
            // each kind of line does something different.
            match line {
                // blocklist entries are blocked until the end of time.
                Line::SeedBlock { entity, id } => match *entity {
                    // a blocked account.
                    "user" => users.entry(id.clone()).or_default().blocked_until = Some(i64::MAX),
                    // a blocked device.
                    "device" => {
                        devices.entry(id.clone()).or_default().blocked_until = Some(i64::MAX)
                    }
                    // a blocked IP.
                    _ => ips.entry(id.clone()).or_default().blocked_until = Some(i64::MAX),
                },
                // activity changes the state of the account only.
                Line::Account { event, .. } => users
                    .entry(event.user_id.clone())
                    .or_default()
                    .record_account(event),
                // a payment is decided and the new state is kept.
                Line::Transaction { label, event } => {
                    // what is known now.
                    let state = users.get(&event.user_id).cloned().unwrap_or_default();
                    // the device and the IP.
                    let entities = Entities {
                        device: devices.get(&event.device_id).cloned().unwrap_or_default(),
                        ip: ips.get(&event.ip).cloned().unwrap_or_default(),
                    };
                    // the decision.
                    let (decision, state, entities) = engine.evaluate(event, &state, &entities);
                    // keep the new state.
                    users.insert(event.user_id.clone(), state);
                    // keep the device.
                    devices.insert(event.device_id.clone(), entities.device);
                    // keep the IP.
                    ips.insert(event.ip.clone(), entities.ip);
                    // count it under its label.
                    let entry = result.entry(*label).or_insert((0, 0));
                    // one more payment.
                    entry.0 += 1;
                    // flagged when the outcome is not allow.
                    entry.1 += usize::from(decision.outcome != Outcome::Allow);
                }
            }
        }
        // done.
        result
    }

    // honest traffic is almost never flagged and every attack type is found most of the time.
    #[test]
    fn the_engine_finds_the_attacks_and_leaves_honest_users_alone() {
        // enough users for stable rates.
        let lines = generate(&Settings {
            seed: 3,
            users: 3_000,
            attacks: 100,
        });
        // the replay.
        let result = replay(&lines);
        // print the table, shown with --nocapture.
        for (label, (total, flagged)) in &result {
            // one line per label.
            println!("{label}: {flagged} of {total} flagged");
        }
        // the honest rate.
        let (honest, honest_flagged) = result["honest"];
        // at most 1% of honest payments are flagged.
        assert!(honest_flagged * 100 <= honest);
        // a burst has 15 payments and only the last few are flagged, so at least one flag per burst is the measure.
        assert!(result["velocity"].1 >= 100);
        // every other attack type is found in at least 80% of the payments.
        for label in [
            "amount",
            "travel",
            "new_device",
            "takeover",
            "blocklist",
            "ring",
        ] {
            // the counts.
            let (total, flagged) = result[label];
            // the rate.
            assert!(flagged * 100 >= total * 80, "{label}: {flagged} of {total}");
        }
    }
}