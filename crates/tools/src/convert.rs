// the event types of the engine and the city table.
use engine::{AccountEvent, AccountEventKind, TransactionEvent, cities};
// the line type shared with the generator.
use crate::generate::Line;
// reading rows into structs.
use serde::{Deserialize, de::DeserializeOwned};
// maps and sets for counting.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::File,
    io::Read,
    net::IpAddr,
};

// longest id and city accepted, the same limits as the server.
const MAX_ID_LEN: usize = 128;
// longest city name accepted.
const MAX_CITY_LEN: usize = 64;
// largest amount accepted, the same limit as the server.
const MAX_AMOUNT: f64 = 1_000_000_000.0;
// most login attempts accepted in one row, a larger number is treated as bad data.
const MAX_LOGIN_ATTEMPTS: u32 = 20;
// seconds between the generated failed logins.
const LOGIN_SPACING: i64 = 30;

// the converted lines together with what happened while reading.
pub type Converted = (Vec<Line>, Report);

// what happened while reading one file.
#[derive(Default)]
pub struct Report {
    // rows read from the file.
    pub read: usize,
    // rows that were refused, with the reason and how many.
    pub rejected: BTreeMap<&'static str, usize>,
    // facts about the data worth looking at.
    pub notes: Vec<String>,
}

// the columns of dataset 1 that are used, the others are ignored.
#[derive(Deserialize)]
struct Ds1Row {
    // the account.
    user_id: String,
    // when the account was created.
    signup_time: String,
    // when the purchase happened.
    purchase_time: String,
    // the amount.
    purchase_value: f64,
    // the device.
    device_id: String,
    // the IP address as a number.
    ip_address: f64,
    // 1 for fraud and 0 for honest.
    class: u8,
}

// the columns of dataset 2 that are used, the others are ignored.
#[derive(Deserialize)]
struct Ds2Row {
    // the transaction id.
    #[serde(rename = "TransactionID")]
    transaction_id: String,
    // the account.
    #[serde(rename = "AccountID")]
    account_id: String,
    // the amount.
    #[serde(rename = "TransactionAmount")]
    amount: f64,
    // when it happened.
    #[serde(rename = "TransactionDate")]
    date: String,
    // the city.
    #[serde(rename = "Location")]
    location: String,
    // the device.
    #[serde(rename = "DeviceID")]
    device_id: String,
    // the IP address as text.
    #[serde(rename = "IP Address")]
    ip: String,
    // how many logins were tried, the last one worked.
    #[serde(rename = "LoginAttempts")]
    login_attempts: u32,
}

// days since 1970-01-01 for a date in the calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    // January and February count as the end of the previous year, which puts the leap day last.
    let y = if month <= 2 { year - 1 } else { year };
    // blocks of 400 years repeat exactly.
    let era = y.div_euclid(400);
    // the year inside its block.
    let year_of_era = y - era * 400;
    // months counted from March.
    let month_from_march = (month + 9) % 12;
    // the day inside the year counted from March.
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    // the day inside the block.
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    // shift so that 1970-01-01 is day 0.
    era * 146_097 + day_of_era - 719_468
}

// turns "2015-02-24 22:55:49" into unix seconds, anything else gives nothing.
fn parse_time(text: &str) -> Option<i64> {
    // exactly 19 characters of date and time.
    if text.len() != 19 || !text.is_ascii() {
        // wrong shape.
        return None;
    }
    // the number between two positions of the text.
    let part = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    // the separators must be in place.
    let bytes = text.as_bytes();
    // date dashes, a space, time colons.
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b' '
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        // wrong shape.
        return None;
    }
    // the six numbers.
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    // hour, minute, second.
    let (hour, minute, second) = (part(11, 13)?, part(14, 16)?, part(17, 19)?);
    // every number must be in its range.
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        // out of range.
        return None;
    }
    // days times seconds per day plus the time of day.
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second)
}

// turns the number of an IP address into the dotted form, numbers above the IPv4 range give nothing.
fn dotted(number: f64) -> Option<String> {
    // the whole part must fit in 32 bits.
    if !(0.0..=4_294_967_295.0).contains(&number) {
        // out of range.
        return None;
    }
    // the four bytes of the number.
    let n = number as u64;
    // written with dots.
    Some(format!(
        "{}.{}.{}.{}",
        n >> 24,
        (n >> 16) & 255,
        (n >> 8) & 255,
        n & 255
    ))
}

// the same rule as the server, a text field is filled, short and free of control characters.
fn valid_text(text: &str, max_len: usize) -> bool {
    // all three conditions.
    !text.is_empty() && text.len() <= max_len && !text.chars().any(char::is_control)
}

// reads every row, converts it and counts the rows that are refused.
fn read_rows<T: DeserializeOwned, R: Read>(
    mut reader: csv::Reader<R>,
    report: &mut Report,
    mut convert: impl FnMut(T, usize) -> Result<Vec<Line>, &'static str>,
) -> Vec<Line> {
    // everything converted so far.
    let mut lines = Vec::new();
    // go through the rows, numbered from 1.
    for (index, row) in reader.deserialize::<T>().enumerate() {
        // one more row read.
        report.read += 1;
        // convert it or note why not.
        let result = match row {
            // the columns fit, now the values are checked.
            Ok(row) => convert(row, index + 1),
            // the row does not have the expected columns or number types.
            Err(_) => Err("row does not match the columns"),
        };
        // keep the lines or count the reason.
        match result {
            // good row.
            Ok(mut more) => lines.append(&mut more),
            // refused row.
            Err(reason) => *report.rejected.entry(reason).or_insert(0) += 1,
        }
    }
    // oldest first, equal times keep file order.
    lines.sort_by_key(Line::time);
    // done.
    lines
}

// converts one row of dataset 1.
fn ds1_line(row: Ds1Row, number: usize) -> Result<Vec<Line>, &'static str> {
    // the two times.
    let signup = parse_time(&row.signup_time).ok_or("bad signup_time")?;
    // the purchase time.
    let purchase = parse_time(&row.purchase_time).ok_or("bad purchase_time")?;
    // an account cannot buy before it exists.
    if purchase < signup {
        // refused.
        return Err("purchase before signup");
    }
    // the ids.
    if !valid_text(&row.user_id, MAX_ID_LEN) || !valid_text(&row.device_id, MAX_ID_LEN) {
        // refused.
        return Err("bad user_id or device_id");
    }
    // the amount.
    if !(0.0..=MAX_AMOUNT).contains(&row.purchase_value) {
        // refused.
        return Err("bad purchase_value");
    }
    // the IP address.
    let ip = dotted(row.ip_address).ok_or("bad ip_address")?;
    // honest rows, plain fraud, and the rows with one second between signup and purchase that are always fraud.
    let label = match (row.class, purchase - signup) {
        // honest.
        (0, _) => "ds1_honest",
        // the shortcut rows get their own label so results can be reported with and without them.
        (1, gap) if gap <= 1 => "ds1_instant_fraud",
        // fraud with a normal gap.
        (1, _) => "ds1_fraud",
        // anything else is not a label.
        _ => return Err("class must be 0 or 1"),
    };
    // the payment as the engine receives it.
    let event = TransactionEvent {
        event_id: format!("ds1-{number}"),
        user_id: row.user_id,
        timestamp: purchase,
        amount: row.purchase_value,
        device_id: row.device_id,
        ip,
        signup_time: Some(signup),
        city: None,
    };
    // one line.
    Ok(vec![Line::Transaction {
        label,
        case: None,
        event,
    }])
}

// converts dataset 1 from any source of CSV text.
fn ds1_from<R: Read>(reader: csv::Reader<R>) -> Converted {
    // the report.
    let mut report = Report::default();
    // the converted rows.
    let lines = read_rows(reader, &mut report, ds1_line);
    // how many rows each user has, to answer whether users repeat.
    let mut per_user: HashMap<&str, usize> = HashMap::new();
    // distinct devices and IP addresses.
    let (mut devices, mut ips) = (HashSet::new(), HashSet::new());
    // count them.
    for line in &lines {
        // only payments exist in this data.
        if let Line::Transaction { event, .. } = line {
            // rows of this user.
            *per_user.entry(&event.user_id).or_insert(0) += 1;
            // this device.
            devices.insert(&event.device_id);
            // this IP.
            ips.insert(&event.ip);
        }
    }
    // the most rows of one user.
    let most = per_user.values().max().copied().unwrap_or(0);
    // the users, devices and addresses.
    report.notes.push(format!(
        "{} users (most rows for one user: {most}), {} devices, {} IP addresses",
        per_user.len(),
        devices.len(),
        ips.len()
    ));
    // done.
    (lines, report)
}

// converts dataset 1 from a file.
pub fn ds1(path: &str) -> Result<Converted, String> {
    // open the file.
    let file = File::open(path).map_err(|e| format!("cannot open {path}: {e}"))?;
    // convert.
    Ok(ds1_from(csv::Reader::from_reader(file)))
}

// converts dataset 2 from any source of CSV text.
fn ds2_from<R: Read>(reader: csv::Reader<R>) -> Converted {
    // the report.
    let mut report = Report::default();
    // the cities that are in the table.
    let known: HashSet<&str> = cities().iter().map(|c| c.0).collect();
    // the cities that are not.
    let mut unknown: BTreeSet<String> = BTreeSet::new();
    // convert every row.
    let lines = read_rows(reader, &mut report, |row: Ds2Row, _number| {
        // the time.
        let time = parse_time(&row.date).ok_or("bad TransactionDate")?;
        // the ids.
        if !valid_text(&row.transaction_id, MAX_ID_LEN)
            || !valid_text(&row.account_id, MAX_ID_LEN)
            || !valid_text(&row.device_id, MAX_ID_LEN)
        {
            // refused.
            return Err("bad id");
        }
        // the amount.
        if !(0.0..=MAX_AMOUNT).contains(&row.amount) {
            // refused.
            return Err("bad TransactionAmount");
        }
        // the IP address must parse.
        let ip = row
            .ip
            .parse::<IpAddr>()
            .map_err(|_| "bad IP Address")?
            .to_string();
        // the login attempts, at least the one that worked.
        if !(1..=MAX_LOGIN_ATTEMPTS).contains(&row.login_attempts) {
            // refused.
            return Err("bad LoginAttempts");
        }
        // a city that the table does not know cannot be used for travel checks, it is kept out and reported.
        let city = if !valid_text(&row.location, MAX_CITY_LEN) {
            // empty or broken.
            None
        } else if known.contains(row.location.as_str()) {
            // known.
            Some(row.location)
        } else {
            // remember the name for the report.
            unknown.insert(row.location);
            // no city on the event.
            None
        };
        // the attempts before the one that worked are failed logins, 30 seconds apart, the last one 30 seconds before the payment.
        let failed = i64::from(row.login_attempts) - 1;
        // the failed logins.
        let mut lines: Vec<Line> = (0..failed)
            .map(|i| Line::Account {
                label: "ds2_honest",
                event: AccountEvent {
                    user_id: row.account_id.clone(),
                    timestamp: time - (failed - i) * LOGIN_SPACING,
                    kind: AccountEventKind::FailedLogin,
                },
            })
            .collect();
        // the payment, no signup time exists in this data.
        lines.push(Line::Transaction {
            label: "ds2_honest",
            case: None,
            event: TransactionEvent {
                event_id: row.transaction_id,
                user_id: row.account_id,
                timestamp: time,
                amount: row.amount,
                device_id: row.device_id,
                ip,
                signup_time: None,
                city,
            },
        });
        // the failed logins and the payment.
        Ok(lines)
    });
    // tell which cities are missing from the table.
    if !unknown.is_empty() {
        // the names.
        report.notes.push(format!(
            "cities not in the city table, kept out of the events: {}",
            unknown.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    // done.
    (lines, report)
}

// converts dataset 2 from a file.
pub fn ds2(path: &str) -> Result<Converted, String> {
    // open the file.
    let file = File::open(path).map_err(|e| format!("cannot open {path}: {e}"))?;
    // convert.
    Ok(ds2_from(csv::Reader::from_reader(file)))
}

// tests with the sample lines of both files.
#[cfg(test)]
mod tests {
    // everything above.
    use super::*;

    // the label of the nth payment.
    fn labels(lines: &[Line]) -> Vec<&'static str> {
        // only payments.
        lines
            .iter()
            .filter(|l| matches!(l, Line::Transaction { .. }))
            .map(Line::label)
            .collect()
    }

    // dates become the right unix seconds and bad text is refused.
    #[test]
    fn times_are_parsed() {
        // a date that is known by heart.
        assert_eq!(parse_time("2023-11-14 22:13:20"), Some(1_700_000_000));
        // a date in 2015.
        assert_eq!(parse_time("2015-02-24 22:55:49"), Some(1_424_818_549));
        // a date in 2023.
        assert_eq!(parse_time("2023-04-11 16:29:14"), Some(1_681_230_554));
        // the start of the unix time.
        assert_eq!(parse_time("1970-01-01 00:00:00"), Some(0));
        // a leap day.
        assert_eq!(parse_time("2024-03-01 00:00:00"), Some(1_709_251_200));
        // month 13.
        assert_eq!(parse_time("2023-13-01 00:00:00"), None);
        // not a date.
        assert_eq!(parse_time("garbage"), None);
        // wrong separator.
        assert_eq!(parse_time("2023-04-11T16:29:14"), None);
    }

    // IP numbers become dotted addresses.
    #[test]
    fn ip_numbers_become_addresses() {
        // a number with a fraction.
        assert_eq!(dotted(732_758_368.799_72).as_deref(), Some("43.173.1.96"));
        // a large number.
        assert_eq!(
            dotted(2_621_473_820.110_95).as_deref(),
            Some("156.64.132.28")
        );
        // above the IPv4 range.
        assert_eq!(dotted(5_000_000_000.0), None);
        // negative.
        assert_eq!(dotted(-1.0), None);
    }

    // the sample of dataset 1, plus bad rows.
    #[test]
    fn dataset_1_rows_are_converted() {
        // the header and the three sample rows, then a purchase before signup, a bad class and a bad IP.
        let text = "\"user_id\",\"signup_time\",\"purchase_time\",\"purchase_value\",\"device_id\",\"source\",\"browser\",\"sex\",\"age\",\"ip_address\",\"class\"\n\
22058,2015-02-24 22:55:49,2015-04-18 02:47:11,34,\"QVPSPJUOCKZAR\",\"SEO\",\"Chrome\",\"M\",39,732758368.79972,0\n\
333320,2015-06-07 20:39:50,2015-06-08 01:38:54,16,\"EOGFQPIZPYXFZ\",\"Ads\",\"Chrome\",\"F\",53,350311387.865908,0\n\
1359,2015-01-01 18:52:44,2015-01-01 18:52:45,15,\"YSSKYOSJHPPLJ\",\"SEO\",\"Opera\",\"M\",53,2621473820.11095,1\n\
1,2015-01-02 10:00:00,2015-01-01 10:00:00,15,\"D\",\"SEO\",\"Opera\",\"M\",53,2621473820.11095,0\n\
2,2015-01-01 10:00:00,2015-03-01 10:00:00,15,\"D\",\"SEO\",\"Opera\",\"M\",53,2621473820.11095,2\n\
3,2015-01-01 10:00:00,2015-03-01 10:00:00,15,\"D\",\"SEO\",\"Opera\",\"M\",53,9999999999.5,0\n";
        // convert.
        let (lines, report) = ds1_from(csv::Reader::from_reader(text.as_bytes()));
        // 6 rows read, 3 kept.
        assert_eq!((report.read, lines.len()), (6, 3));
        // the one second row has its own label, and the lines are in time order.
        assert_eq!(
            labels(&lines),
            ["ds1_instant_fraud", "ds1_honest", "ds1_honest"]
        );
        // every refusal has its reason.
        assert_eq!(report.rejected["purchase before signup"], 1);
        // bad label.
        assert_eq!(report.rejected["class must be 0 or 1"], 1);
        // bad address.
        assert_eq!(report.rejected["bad ip_address"], 1);
    }

    // the sample of dataset 2, a row with 4 login attempts and a row with an unknown city.
    #[test]
    fn dataset_2_rows_are_converted() {
        // the header, the three sample rows, one with 4 attempts and one with an unknown city.
        let text = "TransactionID,AccountID,TransactionAmount,TransactionDate,TransactionType,Location,DeviceID,IP Address,MerchantID,Channel,CustomerAge,CustomerOccupation,TransactionDuration,LoginAttempts,AccountBalance,PreviousTransactionDate\n\
TX000001,AC00128,14.09,2023-04-11 16:29:14,Debit,San Diego,D000380,162.198.218.92,M015,ATM,70,Doctor,81,1,5112.21,2024-11-04 08:08:08\n\
TX000002,AC00455,376.24,2023-06-27 16:44:19,Debit,Houston,D000051,13.149.61.4,M052,ATM,68,Doctor,141,1,13758.91,2024-11-04 08:09:35\n\
TX000003,AC00019,126.29,2023-07-10 18:16:08,Debit,Mesa,D000235,215.97.143.157,M009,Online,19,Student,56,1,1122.35,2024-11-04 08:07:04\n\
TX000004,AC00019,50.00,2023-07-11 18:16:08,Debit,Atlantis,D000235,215.97.143.157,M009,Online,19,Student,56,4,1122.35,2024-11-04 08:07:04\n";
        // convert.
        let (lines, report) = ds2_from(csv::Reader::from_reader(text.as_bytes()));
        // 4 payments and 3 failed logins.
        assert_eq!((report.read, lines.len()), (4, 7));
        // the failed logins come 90, 60 and 30 seconds before the payment.
        let fourth = parse_time("2023-07-11 18:16:08").unwrap();
        // the account lines.
        let times: Vec<i64> = lines
            .iter()
            .filter_map(|l| match l {
                Line::Account { event, .. } => Some(event.timestamp),
                _ => None,
            })
            .collect();
        // the times.
        assert_eq!(times, [fourth - 90, fourth - 60, fourth - 30]);
        // the unknown city is reported and the known ones are not.
        assert!(report.notes[0].contains("Atlantis") && !report.notes[0].contains("Mesa"));
        // the known city stays on its event.
        assert!(lines.iter().any(|l| matches!(l, Line::Transaction { event, .. } if event.city.as_deref() == Some("Mesa"))));
    }
}