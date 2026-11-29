// the generator itself.
mod generate;
// the seeded random numbers.
mod rng;

// reading arguments, creating the file and writing fast.
use std::{
    env,
    fs::File,
    io::{BufWriter, Write},
    process::ExitCode,
};

// how to call the program.
const USAGE: &str = "usage: tools <output file> [--seed N] [--users N] [--attacks N]";

// runs the generator and turns a failure into an exit code.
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

// reads the arguments, generates and writes the file.
fn run() -> Result<(), String> {
    // the arguments after the program name.
    let mut args = env::args().skip(1);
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
    // create the file.
    let file = File::create(&path).map_err(|e| format!("cannot create {path}: {e}"))?;
    // buffered, so each line is not a separate write to the disk.
    let mut out = BufWriter::new(file);
    // one JSON object per line.
    for line in &lines {
        // the object.
        serde_json::to_writer(&mut out, line).map_err(|e| format!("cannot write {path}: {e}"))?;
        // the line break.
        out.write_all(b"\n")
            .map_err(|e| format!("cannot write {path}: {e}"))?;
    }
    // push the rest of the buffer to the disk.
    out.flush()
        .map_err(|e| format!("cannot write {path}: {e}"))?;
    // the counts per label.
    for (label, count) in generate::summary(&lines) {
        // one line each.
        println!("{label}: {count}");
    }
    // done.
    Ok(())
}