// the line types of a JSON Lines file, the percentile helper and the events that go over the wire.
use crate::{replay::Input, report::percentile};
use engine::{AccountEvent, TransactionEvent};
// the HTTP client and its answer type.
use reqwest::Client;
// counting answers by status code.
use std::collections::BTreeMap;
// reading the file, sharing counters between tasks and measuring time.
use std::{
    fs::File,
    io::{BufRead, BufReader},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

// seconds added to every timestamp for each pass over the file, 40 days, so each pass lies after the one before.
const PASS_SHIFT: i64 = 40 * 24 * 3600;

// what the user asked for on the command line.
pub struct Options {
    // the address of the engine, for example http://127.0.0.1:3001.
    pub url: String,
    // how many requests to send in total.
    pub events: usize,
    // how many requests may be in flight at once.
    pub connections: usize,
    // requests per second, none means as fast as the engine answers.
    pub rate: Option<u64>,
    // allows an address that is not on this computer.
    pub allow_remote: bool,
}

// one thing the file can send.
enum Item {
    // a payment for /v1/evaluate.
    Pay(TransactionEvent),
    // a failed login or password change for /v1/account-events.
    Account(AccountEvent),
}

// what one worker measured.
#[derive(Default)]
struct Measured {
    // microseconds from the planned start of a request until its full answer arrived.
    micros: Vec<u64>,
    // answers by status code.
    statuses: BTreeMap<u16, u64>,
    // requests that got no answer at all.
    failed: u64,
}

// true when the address points at this computer.
fn is_local(url: &str) -> bool {
    // the host sits between http:// and the next colon or slash.
    let host = url
        .trim_start_matches("http://")
        .split([':', '/'])
        .next()
        .unwrap_or("");
    // only this computer counts as local.
    matches!(host, "127.0.0.1" | "localhost")
}

// reads the payments and account events of the file, the blocklist entries cannot be sent over the API.
fn read_items(path: &str) -> Result<Vec<Item>, String> {
    // open the file.
    let file = File::open(path).map_err(|e| format!("cannot open {path}: {e}"))?;
    // the items in file order, which is time order.
    let mut items = Vec::new();
    // go through the lines.
    for (index, line) in BufReader::new(file).lines().enumerate() {
        // a read problem stops the run.
        let line = line.map_err(|e| format!("{path} line {}: {e}", index + 1))?;
        // an unreadable line stops the run with its number.
        match serde_json::from_str(&line).map_err(|e| format!("{path} line {}: {e}", index + 1))? {
            // payments are sent.
            Input::Transaction { event, .. } => items.push(Item::Pay(event)),
            // account events are sent.
            Input::Account { event } => items.push(Item::Account(event)),
            // blocklist entries have no route.
            Input::SeedBlock { .. } => {}
        }
    }
    // nothing to send is an error.
    if items.is_empty() {
        return Err(format!("{path} has no payments"));
    }
    Ok(items)
}

// builds request number i, later passes get new ids and later timestamps so the engine sees new events.
fn request(items: &[Item], i: usize) -> (&'static str, String) {
    // which pass over the file, and which item inside it.
    let pass = (i / items.len()) as i64;
    // the item of this request.
    let item = &items[i % items.len()];
    // the shift in seconds and the id suffix of this pass.
    let shift = pass * PASS_SHIFT;
    // the first pass keeps every id as it is.
    let tag = |id: &str| {
        if pass == 0 {
            id.to_string()
        } else {
            format!("{id}-p{pass}")
        }
    };
    match item {
        // a payment.
        Item::Pay(e) => {
            // a changed copy.
            let mut e = e.clone();
            // new ids for the event, user and device, the IP stays so shared IPs stay shared.
            e.event_id = tag(&e.event_id);
            e.user_id = tag(&e.user_id);
            e.device_id = tag(&e.device_id);
            // later times.
            e.timestamp += shift;
            // the signup time moves with the payment.
            e.signup_time = e.signup_time.map(|s| s + shift);
            (
                "/v1/evaluate",
                serde_json::to_string(&e).unwrap_or_default(),
            )
        }
        // an account event.
        Item::Account(e) => {
            // a changed copy with a new user id and a later time.
            let mut e = e.clone();
            e.user_id = tag(&e.user_id);
            e.timestamp += shift;
            (
                "/v1/account-events",
                serde_json::to_string(&e).unwrap_or_default(),
            )
        }
    }
}

// sends one request and returns the status code, none when no answer came.
async fn send(client: &Client, url: &str, key: &str, body: String) -> Option<u16> {
    // post the JSON with the key.
    let response = client
        .post(url)
        .header("x-api-key", key)
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .ok()?;
    // the status first, then the whole body, so the time includes the full answer.
    let status = response.status().as_u16();
    // read the body to the end.
    response.bytes().await.ok()?;
    Some(status)
}

// everything the workers share.
struct Shared {
    // the HTTP client with its pooled connections.
    client: Client,
    // the address of the engine.
    base: String,
    // the API key.
    key: String,
    // the events to send.
    items: Vec<Item>,
    // the next request number to take.
    next: AtomicUsize,
    // how many requests to send in total.
    total: usize,
    // the moment the run started.
    start: Instant,
    // requests per second, none means as fast as possible.
    rate: Option<u64>,
}

// one worker takes the next request number again and again until all are done.
async fn worker(shared: Arc<Shared>) -> Measured {
    // the results of this worker.
    let mut measured = Measured::default();
    loop {
        // take the next request number.
        let i = shared.next.fetch_add(1, Ordering::Relaxed);
        // all requests are taken.
        if i >= shared.total {
            return measured;
        }
        // the planned start, with a rate each request has its own slot on the clock.
        let planned = match shared.rate {
            // wait for the slot, a slow engine makes later requests start late and the latency shows it.
            Some(r) => {
                // the slot of request i.
                let at = shared.start + Duration::from_secs_f64(i as f64 / r as f64);
                // sleep until then.
                tokio::time::sleep_until(tokio::time::Instant::from_std(at)).await;
                at
            }
            // without a rate the request starts at once.
            None => Instant::now(),
        };
        // build and send.
        let (path, body) = request(&shared.items, i);
        let url = format!("{}{path}", shared.base);
        match send(&shared.client, &url, &shared.key, body).await {
            // an answer, count it and keep its time.
            Some(status) => {
                *measured.statuses.entry(status).or_insert(0) += 1;
                measured.micros.push(planned.elapsed().as_micros() as u64);
            }
            // no answer.
            None => measured.failed += 1,
        }
    }
}

// runs the whole load test and prints the result.
pub async fn run(path: &str, options: Options) -> Result<(), String> {
    // only plain http is supported, the test is meant for a local engine.
    if !options.url.starts_with("http://") {
        return Err("the address must start with http://".to_string());
    }
    // a remote engine needs an explicit flag.
    if !is_local(&options.url) && !options.allow_remote {
        return Err("refusing a non local address, add --allow-remote to send anyway".to_string());
    }
    // the key comes from the environment, never from the command line or the code.
    let key =
        std::env::var("API_KEY").map_err(|_| "set API_KEY in this terminal first".to_string())?;
    // the address without a trailing slash.
    let base = options.url.trim_end_matches('/').to_string();
    // the events to send.
    let items = read_items(path)?;
    // one client shares its connections between all workers.
    let client = Client::builder()
        .pool_max_idle_per_host(options.connections)
        .build()
        .map_err(|e| e.to_string())?;
    // the engine must answer the health check before anything starts.
    let health = client.get(format!("{base}/health")).send().await;
    if !health.is_ok_and(|r| r.status().is_success()) {
        return Err(format!("no healthy engine at {base}"));
    }
    // the first request is sent alone, so a wrong key or a bad event stops the run with a clear message.
    let (first_path, first_body) = request(&items, 0);
    match send(&client, &format!("{base}{first_path}"), &key, first_body).await {
        // the engine accepted it.
        Some(200) | Some(204) => {}
        // anything else is a setup problem.
        other => {
            return Err(format!(
                "the first request got {other:?}, check API_KEY and the engine log"
            ));
        }
    }
    // everything the workers share, the clock starts here so planned slots count from now.
    let shared = Arc::new(Shared {
        client,
        base,
        key,
        items,
        next: AtomicUsize::new(0),
        total: options.events,
        start: Instant::now(),
        rate: options.rate,
    });
    // start the workers.
    let handles: Vec<_> = (0..options.connections.max(1))
        .map(|_| tokio::spawn(worker(shared.clone())))
        .collect();
    // gather what every worker measured.
    let mut all = Measured::default();
    for handle in handles {
        // a crashed worker is an error.
        let part = handle.await.map_err(|e| e.to_string())?;
        // merge.
        all.micros.extend(part.micros);
        all.failed += part.failed;
        for (status, count) in part.statuses {
            *all.statuses.entry(status).or_insert(0) += count;
        }
    }
    // the total time of the run.
    let seconds = shared.start.elapsed().as_secs_f64();
    print_report(&options, &mut all, seconds);
    Ok(())
}

// prints the numbers.
fn print_report(options: &Options, all: &mut Measured, seconds: f64) {
    // sorted for the percentiles.
    all.micros.sort_unstable();
    // answers received.
    let answered = all.micros.len();
    // microseconds to milliseconds with two decimals.
    let ms = |p: usize| percentile(&all.micros, p) as f64 / 1000.0;
    println!("\nload test against {}", options.url);
    // the mode line.
    match options.rate {
        Some(r) => println!(
            "mode: open loop at {r} requests per second, up to {} in flight",
            options.connections
        ),
        None => println!(
            "mode: closed loop, {} connections, as fast as the engine answers",
            options.connections
        ),
    }
    println!(
        "requests answered {answered} of {} in {seconds:.1} s: {:.0} per second",
        options.events,
        answered as f64 / seconds
    );
    println!("requests without any answer: {}", all.failed);
    // the status codes.
    for (status, count) in &all.statuses {
        println!("  status {status}: {count}");
    }
    println!(
        "latency from planned start to full answer: median {:.2} ms, p95 {:.2} ms, p99 {:.2} ms, max {:.2} ms",
        ms(50),
        ms(95),
        ms(99),
        all.micros.last().copied().unwrap_or(0) as f64 / 1000.0
    );
    // the machine for the README, the processor name has to be added by hand.
    let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
    println!("machine: {cores} logical cores, {}", std::env::consts::OS);
}