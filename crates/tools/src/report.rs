// the answers of a replay and the list of rules.
use crate::replay::{RULES, Record, Replay};
// the outcome type of the engine.
use engine::Outcome;
// sorted maps, so every report prints in the same order.
use std::collections::BTreeMap;

// labels of honest traffic, these are the false alarm side of every measure.
const HONEST: [&str; 3] = ["honest", "ds1_honest", "ds2_honest"];
// the blocked ring starter is caught by the blocklist by construction, so it counts on neither side.
const NEUTRAL: [&str; 1] = ["ring_seed"];
// the false alarm budgets of the report, as shares of honest payments.
const BUDGETS: [f64; 3] = [0.005, 0.01, 0.02];
// the score thresholds of the sweep.
const THRESHOLDS: [u32; 6] = [20, 40, 60, 80, 100, 120];

// settings of the report.
pub struct Options {
    // labels left out of the attack side, for example the one second rows of dataset 1.
    pub exclude: Vec<String>,
}

// the number of attack payments each rule fired on, in the order of RULES.
pub type Coverage = [usize; 9];

// a part as a percentage of a whole, an empty whole gives zero.
fn percent(part: usize, whole: usize) -> f64 {
    // avoid dividing by zero.
    if whole == 0 {
        0.0
    } else {
        part as f64 * 100.0 / whole as f64
    }
}

// the value at a percentile of a sorted list, an empty list gives zero.
pub fn percentile(sorted: &[u64], p: usize) -> u64 {
    // the position, never past the last item.
    sorted
        .get((sorted.len() * p / 100).min(sorted.len().saturating_sub(1)))
        .copied()
        .unwrap_or(0)
}

// the lowest score threshold that flags at most the budget share of the honest payments.
fn threshold_for_budget(honest_scores: &[u32], budget: f64) -> u32 {
    // honest scores from high to low.
    let mut sorted = honest_scores.to_vec();
    // sort.
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    // how many honest payments may be flagged.
    let allowed = (budget * sorted.len() as f64) as usize;
    // a threshold just above the score at that position flags no more than allowed.
    sorted.get(allowed).map_or(0, |score| score + 1)
}

// how many scores are at or above a threshold.
fn at_least(scores: &[u32], threshold: u32) -> usize {
    // count them.
    scores.iter().filter(|s| **s >= threshold).count()
}

// a number of a payment that a simple baseline looks at.
type Measure = fn(&Record) -> f64;

// the cutoff that keeps the share of flagged honest values inside the rate, a value above the cutoff is flagged.
fn cutoff_for_rate(values: &[f64], rate: f64) -> f64 {
    // values from high to low.
    let mut sorted = values.to_vec();
    // sort, total_cmp also orders odd numbers.
    sorted.sort_unstable_by(|a, b| b.total_cmp(a));
    // how many honest payments may be flagged.
    let allowed = (rate * sorted.len() as f64) as usize;
    // flagging everything above the value at that position flags no more than allowed.
    sorted.get(allowed).copied().unwrap_or(f64::NEG_INFINITY)
}

// true when the record is a payment of honest traffic.
fn is_honest(record: &Record) -> bool {
    // the label decides.
    HONEST.contains(&record.label.as_str())
}

// true when the record is an attack payment that counts in this report.
fn is_attack(record: &Record, options: &Options) -> bool {
    // not honest, not the ring starter and not left out.
    !is_honest(record)
        && !NEUTRAL.contains(&record.label.as_str())
        && !options.exclude.contains(&record.label)
}

// how well one rule points at attacks.
pub struct RulePrecision {
    // the name of the rule.
    pub rule: &'static str,
    // flagged honest payments where the rule fired.
    pub flagged_honest: usize,
    // flagged attack payments where the rule fired.
    pub flagged_attack: usize,
    // every payment the rule fired on, counted by label.
    pub by_label: BTreeMap<String, usize>,
}

impl RulePrecision {
    // the share of flagged payments with this rule that were attacks, empty when the rule never took part in a flag.
    pub fn precision(&self) -> Option<f64> {
        // all flagged payments where the rule fired.
        let total = self.flagged_honest + self.flagged_attack;
        // no flags, no answer.
        (total > 0).then(|| self.flagged_attack as f64 / total as f64)
    }
}

// for every rule, counts the payments it fired on by label and the flagged payments by side.
pub fn precision(records: &[Record], options: &Options) -> Vec<RulePrecision> {
    // one entry per rule.
    RULES
        .iter()
        .map(|&rule| {
            // the empty entry.
            let mut entry = RulePrecision {
                rule,
                flagged_honest: 0,
                flagged_attack: 0,
                by_label: BTreeMap::new(),
            };
            // honest and attack payments where the rule fired.
            for record in records
                .iter()
                .filter(|r| (is_honest(r) || is_attack(r, options)) && r.rules.contains(&rule))
            {
                // one more fire under this label.
                *entry.by_label.entry(record.label.clone()).or_insert(0) += 1;
                // only flagged payments count for precision.
                if record.outcome != Outcome::Allow {
                    // the side of the payment.
                    if is_honest(record) {
                        entry.flagged_honest += 1;
                    } else {
                        entry.flagged_attack += 1;
                    }
                }
            }
            // done.
            entry
        })
        .collect()
}

// prints the report of one replay and returns on how many attack payments each rule fired.
pub fn print(name: &str, replay: &Replay, options: &Options) -> Coverage {
    // the answers.
    let records = &replay.records;
    // the headline.
    println!("\n==== {name} ====");
    // the speed of the whole loop.
    println!(
        "{} payments, loop {:.2} s, {:.0} payments per second (engine plus state lookups, one thread, in process)",
        records.len(),
        replay.seconds,
        records.len() as f64 / replay.seconds.max(f64::MIN_POSITIVE)
    );
    // the speed of the engine alone.
    let mut nanos: Vec<u64> = records.iter().map(|r| r.nanos).collect();
    // sort for the percentiles.
    nanos.sort_unstable();
    // median and p99 in microseconds.
    println!(
        "engine only: median {:.2} us, p99 {:.2} us, max {:.2} us",
        percentile(&nanos, 50) as f64 / 1000.0,
        percentile(&nanos, 99) as f64 / 1000.0,
        nanos.last().copied().unwrap_or(0) as f64 / 1000.0
    );

    // honest traffic, how often it is flagged.
    println!("\nhonest traffic (a flag is a review or a block)");
    // one line per honest label.
    for label in HONEST {
        // the payments of this label.
        let group: Vec<&Record> = records.iter().filter(|r| r.label == label).collect();
        // nothing to show.
        if group.is_empty() {
            // next label.
            continue;
        }
        // flagged and blocked.
        let flagged = group.iter().filter(|r| r.outcome != Outcome::Allow).count();
        // blocked.
        let blocked = group.iter().filter(|r| r.outcome == Outcome::Block).count();
        // the line.
        println!(
            "  {label:<16} {:>8} payments  flagged {:>6.2}%  blocked {:>6.2}%",
            group.len(),
            percent(flagged, group.len()),
            percent(blocked, group.len())
        );
    }

    // attack traffic by label, with the cases.
    println!("\nattacks by label (payments flagged, and cases caught when the attack has cases)");
    // payments and flags per label, and for every label its cases with the flag of each case.
    let mut by_label: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
    // cases per label, true when any payment of the case was flagged.
    let mut cases: BTreeMap<&str, BTreeMap<&str, bool>> = BTreeMap::new();
    // go through the attack payments.
    for record in records.iter().filter(|r| is_attack(r, options)) {
        // the label.
        let entry = by_label.entry(record.label.as_str()).or_default();
        // one more payment.
        entry.0 += 1;
        // flagged.
        entry.1 += usize::from(record.outcome != Outcome::Allow);
        // blocked.
        entry.2 += usize::from(record.outcome == Outcome::Block);
        // the case of the payment.
        if let Some(case) = record.case.as_deref() {
            // a case is caught when any of its payments is flagged.
            *cases
                .entry(record.label.as_str())
                .or_default()
                .entry(case)
                .or_insert(false) |= record.outcome != Outcome::Allow;
        }
    }
    // the table.
    for (label, (total, flagged, blocked)) in &by_label {
        // the cases of this label.
        let line = cases.get(label).map_or(String::new(), |c| {
            // caught cases.
            let caught = c.values().filter(|v| **v).count();
            // the text.
            format!(
                "  cases caught {caught} of {} ({:.1}%)",
                c.len(),
                percent(caught, c.len())
            )
        });
        // the line.
        println!(
            "  {label:<18} {total:>8} payments  flagged {:>6.1}%  blocked {:>6.1}%{line}",
            percent(*flagged, *total),
            percent(*blocked, *total)
        );
    }

    // the sweep of the threshold.
    let honest_scores: Vec<u32> = records
        .iter()
        .filter(|r| is_honest(r))
        .map(|r| r.score)
        .collect();
    // the scores of attack payments.
    let attack_scores: Vec<u32> = records
        .iter()
        .filter(|r| is_attack(r, options))
        .map(|r| r.score)
        .collect();
    // only possible with both sides.
    if honest_scores.is_empty() || attack_scores.is_empty() {
        // say why there is no sweep.
        println!(
            "\nno threshold sweep, this file has no {} payments",
            if honest_scores.is_empty() {
                "honest"
            } else {
                "attack"
            }
        );
    } else {
        // the sweep.
        println!("\nthreshold sweep (a payment is flagged at score >= T)");
        // one line per threshold.
        for t in THRESHOLDS {
            // the line.
            println!(
                "  T={t:<4} honest flagged {:>6.2}%   attack payments flagged {:>6.2}%",
                percent(at_least(&honest_scores, t), honest_scores.len()),
                percent(at_least(&attack_scores, t), attack_scores.len())
            );
        }
        // detection at a fixed false alarm budget.
        println!("\ndetection at a fixed false alarm budget");
        // one line per budget.
        for budget in BUDGETS {
            // the threshold that keeps the false alarms inside the budget.
            let t = threshold_for_budget(&honest_scores, budget);
            // the line.
            println!(
                "  budget {:>4.1}%: threshold {t:<4} attack payments flagged {:>6.2}%",
                budget * 100.0,
                percent(at_least(&attack_scores, t), attack_scores.len())
            );
        }
    }

        // the engine against two single threshold rules, only possible with both sides.
    if !honest_scores.is_empty() && !attack_scores.is_empty() {
        // the honest and attack payments.
        let honest_records: Vec<&Record> = records.iter().filter(|r| is_honest(r)).collect();
        // the attack payments.
        let attack_records: Vec<&Record> =
            records.iter().filter(|r| is_attack(r, options)).collect();
        // the share of honest payments the engine flags, each baseline gets the same share.
        let engine_rate = honest_records
            .iter()
            .filter(|r| r.outcome != Outcome::Allow)
            .count() as f64
            / honest_records.len() as f64;
        // the share of attack payments the engine flags.
        let engine_found = attack_records
            .iter()
            .filter(|r| r.outcome != Outcome::Allow)
            .count();
        // the headline.
        println!(
            "\nbaseline comparison (each simple rule is set to flag as many honest payments as the engine does)"
        );
        // the engine itself.
        println!(
            "  {:<32} honest flagged {:>6.2}%   attack payments flagged {:>6.2}%",
            "engine, all nine rules",
            engine_rate * 100.0,
            percent(engine_found, attack_records.len())
        );
        // the two simple rules, each looks at one number of the payment.
        let baselines: [(&str, Measure); 2] = [
            ("amount above a limit", |r| r.amount),
            ("payments per hour above a limit", |r| f64::from(r.hourly)),
        ];
        // one line per simple rule.
        for (name, value) in baselines {
            // the values of the honest payments.
            let honest_values: Vec<f64> = honest_records.iter().map(|r| value(r)).collect();
            // the limit that flags the same share of honest payments.
            let cutoff = cutoff_for_rate(&honest_values, engine_rate);
            // honest payments above the limit.
            let honest_flagged = honest_values.iter().filter(|v| **v > cutoff).count();
            // attack payments above the limit.
            let found = attack_records.iter().filter(|r| value(r) > cutoff).count();
            // the line.
            println!(
                "  {name:<32} honest flagged {:>6.2}%   attack payments flagged {:>6.2}%   (limit {cutoff:.2})",
                percent(honest_flagged, honest_values.len()),
                percent(found, attack_records.len())
            );
        }
    }

    // the rules, how often each fired on honest and on attack payments.
    println!("\nrules");
    // the counts per rule.
    let mut coverage: Coverage = [0; 9];
    // one line per rule.
    for (index, rule) in RULES.iter().enumerate() {
        // fired on honest payments.
        let on_honest = records
            .iter()
            .filter(|r| is_honest(r) && r.rules.contains(rule))
            .count();
        // fired on attack payments.
        let on_attack = records
            .iter()
            .filter(|r| is_attack(r, options) && r.rules.contains(rule))
            .count();
        // keep for the combined table.
        coverage[index] = on_attack;
        // the status in this file.
        let status = match (on_attack, on_honest) {
            (0, 0) => "never fired",
            (0, _) => "fired on honest payments only",
            _ => "fired on attack payments",
        };
        // the line.
        println!("  {rule:<18} honest {on_honest:>7}  attack {on_attack:>7}  {status}");
    }

        // which flagged payments each rule took part in.
    println!(
        "\nrule precision (of the flagged payments where a rule fired, the share that were attacks)"
    );
    // one line per rule.
    for entry in precision(records, options) {
        // the share, or a dash when the rule never took part in a flag.
        let share = entry
            .precision()
            .map_or("      -".to_string(), |p| format!("{:>6.1}%", p * 100.0));
        // the labels the rule fired on, the biggest first.
        let mut labels: Vec<(&String, &usize)> = entry.by_label.iter().collect();
        // sort by count.
        labels.sort_by(|a, b| b.1.cmp(a.1));
        // the biggest three as text.
        let top: Vec<String> = labels
            .iter()
            .take(3)
            .map(|(label, count)| format!("{label} {count}"))
            .collect();
        // the line.
        println!(
            "  {:<18} flagged honest {:>6}  flagged attack {:>6}  precision {share}   fires: {}",
            entry.rule,
            entry.flagged_honest,
            entry.flagged_attack,
            top.join(", ")
        );
    }

    // the counts.
    coverage
}

// prints which files exercised each rule on attack payments, and marks the rules no file exercised.
pub fn print_coverage(files: &[(String, Coverage)]) {
    // the headline.
    println!("\n==== rule coverage over all files (attack payments each rule fired on) ====");
    // the header.
    print!("{:<18}", "rule");
    // one column per file.
    for (name, _) in files {
        // shortened to the file name.
        print!(" {:>14}", name.rsplit(['/', '\\']).next().unwrap_or(name));
    }
    // the status column.
    println!("  status");
    // the number of rules nobody checked.
    let mut unchecked = 0;
    // one line per rule.
    for (index, rule) in RULES.iter().enumerate() {
        // the name.
        print!("{rule:<18}");
        // the counts.
        for (_, coverage) in files {
            // one column.
            print!(" {:>14}", coverage[index]);
        }
        // checked when any file fired it on attack payments.
        let checked = files.iter().any(|(_, c)| c[index] > 0);
        // count the failures.
        unchecked += usize::from(!checked);
        // the status.
        println!("  {}", if checked { "CHECKED" } else { "UNCHECKED" });
    }
    // the verdict.
    if unchecked == 0 {
        // all nine.
        println!("all 9 rules fired on labeled attack payments in at least one file");
    } else {
        // some are missing.
        println!("{unchecked} rule(s) never fired on a labeled attack payment in these files");
    }
}

// tests for the report maths.
#[cfg(test)]
mod tests {
    // everything above.
    use super::*;

        // the cutoff keeps the flagged honest values inside the rate.
    #[test]
    fn cutoff_keeps_the_rate() {
        // 100 values from 1 to 100.
        let values: Vec<f64> = (1..=100).map(f64::from).collect();
        // 10 in 100 may be flagged, so the limit is 90 and only 91 to 100 are above it.
        assert_eq!(cutoff_for_rate(&values, 0.1), 90.0);
        // a rate of zero flags nothing, the limit is the highest value.
        assert_eq!(cutoff_for_rate(&values, 0.0), 100.0);
        // everything allowed flags everything.
        assert_eq!(cutoff_for_rate(&values, 1.0), f64::NEG_INFINITY);
    }

    // percentiles pick the right positions.
    #[test]
    fn percentiles_are_picked() {
        // 100 values from 1 to 100.
        let values: Vec<u64> = (1..=100).collect();
        // the median and the p99.
        assert_eq!(percentile(&values, 50), 51);
        assert_eq!(percentile(&values, 99), 100);
        // an empty list.
        assert_eq!(percentile(&[], 99), 0);
    }

    // the threshold keeps the false alarms inside the budget.
    #[test]
    fn budget_thresholds_keep_false_alarms_inside() {
        // 100 honest scores, 0 to 99.
        let scores: Vec<u32> = (0..100).collect();
        // 1% of 100 is one payment, so only the top score may be flagged.
        let t = threshold_for_budget(&scores, 0.01);
        // the threshold is just above the second highest score.
        assert_eq!(t, 99);
        // one honest payment is flagged.
        assert_eq!(at_least(&scores, t), 1);
        // a budget that allows everything gives threshold zero.
        assert_eq!(threshold_for_budget(&scores, 1.0), 0);
    }
}
