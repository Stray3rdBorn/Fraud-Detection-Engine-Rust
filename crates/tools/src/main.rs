// the generator, the dataset converters, the replay with its report and the file writing.
mod convert;
mod generate;
mod load;
mod output;
mod replay;
mod report;
mod rng;

// reading arguments and exit codes.
use std::{env, process::ExitCode};

// how to call the program.
const USAGE: &str = "usage:\n  tools generate <output file> [--seed N] [--users N] [--attacks N]\n  tools ds1 <Fraud_Data.csv> <output file>\n  tools ds2 <bank csv> <output file>\n  tools replay <file.jsonl>... [--exclude label,label] \n  tools load <file.jsonl> [--url http://127.0.0.1:3001] [--events N] [--connections N] [--rate N] [--allow-remote]";

// runs the command and turns a failure into an exit code.
fn main() -> ExitCode {
    // run and look at the result.
    match run() {
        // everything worked.
        Ok(()) => ExitCode::SUCCESS,
        // print the reason and fail.
        Err(message) => {
            // to the error stream.
            eprintln!("{message}");
            // a non zero code.
            ExitCode::FAILURE
        }
    }
}

// picks the command and runs it.
fn run() -> Result<(), String> {
    // the arguments after the program name.
    let args: Vec<String> = env::args().skip(1).collect();
    // the first one is the command.
    match args.first().map(String::as_str) {
        // the generator.
        Some("generate") => generate_command(&args[1..]),
        // dataset 1.
        Some("ds1") => convert_command(&args[1..], convert::ds1),
        // dataset 2.
        Some("ds2") => convert_command(&args[1..], convert::ds2),
        // the replay and its report.
        Some("replay") => replay_command(&args[1..]),
        // the HTTP load test.
        Some("load") => load_command(&args[1..]),
        // nothing or something unknown.
        _ => Err(USAGE.to_string()),
    }
}

// builds the fake data set.
fn generate_command(args: &[String]) -> Result<(), String> {
    // the arguments after the command.
    let mut args = args.iter();
    // the first one is the output file.
    let path = args.next().ok_or(USAGE)?;
    // the defaults match dataset.md: 40,000 honest users and 500 cases per attack.
    let mut settings = generate::Settings {
        seed: 1,
        users: 40_000,
        attacks: 500,
    };
    // the rest are flag and value pairs.
    while let Some(flag) = args.next() {
        // every flag needs a value.
        let value = args.next().ok_or(USAGE)?;
        // the value must be a whole number.
        let number: u64 = value
            .parse()
            .map_err(|_| format!("{flag} needs a whole number"))?;
        // store it under the right setting.
        match flag.as_str() {
            "--seed" => settings.seed = number,
            "--users" => settings.users = number,
            "--attacks" => settings.attacks = number,
            _ => return Err(format!("unknown flag {flag}\n{USAGE}")),
        }
    }
    // build the data.
    let lines = generate::generate(&settings);
    // write the file.
    output::write(path, &lines)?;
    // the counts per label.
    output::print_summary(&lines);
    // done.
    Ok(())
}

// converts one dataset file and prints what happened.
fn convert_command(
    args: &[String],
    convert: fn(&str) -> Result<convert::Converted, String>,
) -> Result<(), String> {
    // the input file and the output file.
    let [input, path] = args else {
        return Err(USAGE.to_string());
    };
    // convert.
    let (lines, report) = convert(input)?;
    // write the file.
    output::write(path, &lines)?;
    // how many rows were read and written.
    println!("rows read: {}, lines written: {}", report.read, lines.len());
    // the refused rows with their reasons.
    for (reason, count) in &report.rejected {
        // one line per reason.
        println!("refused: {reason}: {count}");
    }
    // the facts about the data.
    for note in &report.notes {
        // one line each.
        println!("note: {note}");
    }
    // the counts per label.
    output::print_summary(&lines);
    // done.
    Ok(())
}

// replays every file through a fresh engine and prints one report per file and a coverage table.
fn replay_command(args: &[String]) -> Result<(), String> {
    // the files and the labels to leave out.
    let mut files = Vec::new();
    // labels left out of the attack side.
    let mut options = report::Options {
        exclude: Vec::new(),
    };
    // go through the arguments.
    let mut args = args.iter();
    // one at a time.
    while let Some(arg) = args.next() {
        // the exclude flag takes a comma separated list.
        if arg == "--exclude" {
            // the list.
            let list = args.next().ok_or(USAGE)?;
            // split it.
            options.exclude = list.split(',').map(str::to_string).collect();
        } else {
            // anything else is a file.
            files.push(arg.clone());
        }
    }
    // at least one file.
    if files.is_empty() {
        // nothing to do.
        return Err(USAGE.to_string());
    }
    // the coverage of every file.
    let mut coverage = Vec::new();
    // one replay per file, each with a fresh engine state.
    for path in files {
        // open the file.
        let file = std::fs::File::open(&path).map_err(|e| format!("cannot open {path}: {e}"))?;
        // replay it.
        let replay = replay::replay(std::io::BufReader::new(file))?;
        // print the report and keep the rule counts.
        let counts = report::print(&path, &replay, &options);
        // keep them for the combined table.
        coverage.push((path, counts));
    }
    // the combined table.
    report::print_coverage(&coverage);
    // done.
    Ok(())
}

// sends the events of a file to a running engine and prints the speed.
fn load_command(args: &[String]) -> Result<(), String> {
    // the file comes first.
    let mut args = args.iter();
    // the path of the events.
    let path = args.next().ok_or(USAGE)?;
    // the defaults, the engine of this project listens on 3001 and the plan is 3 million requests.
    let mut options = load::Options {
        url: "http://127.0.0.1:3001".to_string(),
        events: 3_000_000,
        connections: 64,
        rate: None,
        allow_remote: false,
    };
    // go through the flags.
    while let Some(flag) = args.next() {
        // flags without a value.
        if flag == "--allow-remote" {
            options.allow_remote = true;
            continue;
        }
        // every other flag has a value.
        let value = args.next().ok_or(USAGE)?;
        // a number where one is needed.
        let number = || {
            value
                .parse::<u64>()
                .map_err(|_| format!("{flag} needs a whole number"))
        };
        match flag.as_str() {
            "--url" => options.url = value.clone(),
            "--events" => options.events = number()? as usize,
            "--connections" => options.connections = number()? as usize,
            "--rate" => options.rate = Some(number()?),
            _ => return Err(USAGE.to_string()),
        }
    }
    // the load test needs an async runtime.
    tokio::runtime::Runtime::new()
        .map_err(|e| e.to_string())?
        .block_on(load::run(path, options))
}