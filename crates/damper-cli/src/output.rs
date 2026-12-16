//! What each command prints: text for people, and JSON for scripts. The JSON shapes are described by
//! `damper schema` (see `schema.rs`), and the tests check real output against them.

use std::fmt::Write as _;

use damper::{Amount, Holder, Record, Refusal, Status};
use serde_json::{json, Value as Json};

/// A command's answer, as text and as JSON.
pub struct Answer {
    pub text: String,
    pub json: Json,
}

pub fn json_text(value: &Json) -> String {
    format!(
        "{}\n",
        serde_json::to_string_pretty(value).unwrap_or_default()
    )
}

/// A size for people, in the largest binary unit that keeps one decimal.
fn size(bytes: u64) -> String {
    const UNITS: [(&str, u64); 4] = [
        ("TiB", 1 << 40),
        ("GiB", 1 << 30),
        ("MiB", 1 << 20),
        ("KiB", 1 << 10),
    ];
    match UNITS.iter().find(|(_, scale)| bytes >= *scale) {
        Some((unit, scale)) => format!("{:.1}{unit}", bytes as f64 / *scale as f64),
        None => Amount::Bytes(bytes).to_string(),
    }
}

fn holder_json(holder: &Holder) -> Json {
    match *holder {
        Holder::Lock { pid } => json!({ "kind": "lock", "pid": pid }),
        Holder::Process { pid, started } => {
            json!({ "kind": "process", "pid": pid, "started": started })
        }
    }
}

/// A permit as every output prints it in JSON.
fn permit_json(record: &Record) -> Json {
    json!({
        "id": record.id.as_str(),
        "consumer": record.consumer.as_str(),
        "class": record.class.as_str(),
        "memory": record.cost.memory,
        "disk": record.cost.disk,
        "holder": holder_json(&record.holder),
        "seq": record.seq,
    })
}

/// A permit on one line: id, consumer, class, memory, disk, holding process.
fn permit_line(record: &Record) -> String {
    format!(
        "{}\t{}\t{}\t{} memory\t{} disk\tprocess {}",
        record.id,
        record.consumer,
        record.class.as_str(),
        size(record.cost.memory),
        size(record.cost.disk),
        record.holder.pid()
    )
}

pub fn listed(status: &Status) -> Answer {
    let mut text = String::new();
    let _ = writeln!(
        text,
        "memory: {} of {} used, {} reserved for real work; machine {} at {} pressure",
        size(status.used.memory),
        size(status.budget.memory),
        size(status.budget.memory_reserve),
        size(status.reading.memory_total),
        status.reading.pressure.as_str()
    );
    let _ = writeln!(
        text,
        "disk: {} of {} used, {} reserved for real work; {} free",
        size(status.used.disk),
        size(status.budget.disk),
        size(status.budget.disk_reserve),
        size(status.reading.disk_available)
    );
    if status.permits.is_empty() {
        text.push_str("no permits\n");
    }
    for permit in &status.permits {
        let footprint = permit
            .footprint
            .map(|bytes| format!("\tusing {}", size(bytes)))
            .unwrap_or_default();
        let _ = writeln!(text, "{}{footprint}", permit_line(&permit.record));
    }
    let permits: Vec<Json> = status
        .permits
        .iter()
        .map(|permit| {
            let mut json = permit_json(&permit.record);
            json["footprint"] = json!(permit.footprint);
            json
        })
        .collect();
    Answer {
        text,
        json: json!({
            "budget": {
                "memory": status.budget.memory,
                "memory_reserve": status.budget.memory_reserve,
                "disk": status.budget.disk,
                "disk_reserve": status.budget.disk_reserve,
            },
            "machine": {
                "memory_total": status.reading.memory_total,
                "pressure": status.reading.pressure.as_str(),
                "disk_available": status.reading.disk_available,
            },
            "used": { "memory": status.used.memory, "disk": status.used.disk },
            "permits": permits,
        }),
    }
}

pub fn admitted(record: &Record) -> Answer {
    Answer {
        text: format!("admitted: {}\n", permit_line(record)),
        json: json!({ "admitted": true, "permit": permit_json(record) }),
    }
}

pub fn refused(refusal: &Refusal) -> Answer {
    let mut text = format!(
        "refused: {} ({})\n",
        refusal.reason.describe(),
        refusal.reason.code()
    );
    if !refusal.to_drop.is_empty() {
        text.push_str("drop first:\n");
    }
    for record in &refusal.to_drop {
        let _ = writeln!(text, "  {}", permit_line(record));
    }
    Answer {
        text,
        json: json!({
            "admitted": false,
            "reason": refusal.reason.code(),
            "message": refusal.reason.describe(),
            "to_drop": refusal.to_drop.iter().map(permit_json).collect::<Vec<_>>(),
        }),
    }
}

pub fn released(id: &str) -> Answer {
    Answer {
        text: format!("released permit {id}\n"),
        json: json!({ "released": id }),
    }
}

pub fn cleared(count: usize) -> Answer {
    Answer {
        text: format!("removed {count} permits\n"),
        json: json!({ "removed": count }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_short_for_people() {
        assert_eq!(size(0), "0B");
        assert_eq!(size(1000), "1000B");
        assert_eq!(size(1536), "1.5KiB");
        assert_eq!(size(12 << 30), "12.0GiB");
    }
}
