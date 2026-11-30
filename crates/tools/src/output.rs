// the line type that every command produces.
use crate::generate::{Line, summary};
// creating the file and writing fast.
use std::{
    fs::File,
    io::{BufWriter, Write},
};

// writes the lines as JSON Lines, one JSON object per line.
pub fn write(path: &str, lines: &[Line]) -> Result<(), String> {
    // create the file.
    let file = File::create(path).map_err(|e| format!("cannot create {path}: {e}"))?;
    // buffered, so each line is not a separate write to the disk.
    let mut out = BufWriter::new(file);
    // one JSON object per line.
    for line in lines {
        // the object.
        serde_json::to_writer(&mut out, line).map_err(|e| format!("cannot write {path}: {e}"))?;
        // the line break.
        out.write_all(b"\n")
            .map_err(|e| format!("cannot write {path}: {e}"))?;
    }
    // push the rest of the buffer to the disk.
    out.flush().map_err(|e| format!("cannot write {path}: {e}"))
}

// prints how many lines each label has.
pub fn print_summary(lines: &[Line]) {
    // one line per label.
    for (label, count) in summary(lines) {
        // label and count.
        println!("{label}: {count}");
    }
}