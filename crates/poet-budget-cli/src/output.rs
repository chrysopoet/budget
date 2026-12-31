//! What each command prints: text for people, and JSON for scripts. The JSON shapes are described by
//! `poet-budget schema` (see `schema.rs`), and the tests check real output against them.

use std::fmt::Write as _;

use poet_budget::{Amount, BudgetSpec, Field, Holder, Record, Refusal, Status};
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

fn permits_with_footprint_json(status: &Status) -> Vec<Json> {
    status
        .permits
        .iter()
        .map(|permit| {
            let mut json = permit_json(&permit.record);
            json["footprint"] = json!(permit.footprint);
            json
        })
        .collect()
}

fn settings_json(spec: &BudgetSpec) -> Json {
    Field::ALL
        .into_iter()
        .map(|field| (field.key().to_string(), json!(spec.get(field).to_string())))
        .collect()
}

pub fn status(status: &Status, spec: &BudgetSpec) -> Answer {
    let mem_headroom = status.budget.memory.saturating_sub(status.used.memory);
    let disk_headroom = status.budget.disk.saturating_sub(status.used.disk);
    let spec_mem_headroom = status
        .budget
        .memory
        .saturating_sub(status.budget.memory_reserve)
        .saturating_sub(status.used.memory);
    let spec_disk_headroom = status
        .budget
        .disk
        .saturating_sub(status.budget.disk_reserve)
        .saturating_sub(status.used.disk);

    let mut text = String::new();
    let _ = writeln!(
        text,
        "Machine:  {} RAM ({} pressure) | {} free disk",
        size(status.reading.memory_total),
        status.reading.pressure.as_str(),
        size(status.reading.disk_available),
    );
    let _ = writeln!(
        text,
        "Memory:   {} / {} used ({} headroom; {} reserved for real work) [budget {}, reserve {}]",
        size(status.used.memory),
        size(status.budget.memory),
        size(mem_headroom),
        size(status.budget.memory_reserve),
        spec.memory,
        spec.memory_reserve,
    );
    let _ = writeln!(
        text,
        "Disk:     {} / {} used ({} headroom; {} reserved for real work) [budget {}, reserve {}]",
        size(status.used.disk),
        size(status.budget.disk),
        size(disk_headroom),
        size(status.budget.disk_reserve),
        spec.disk,
        spec.disk_reserve,
    );
    if status.permits.is_empty() {
        text.push_str("Permits:  none active\n");
    } else {
        let _ = writeln!(text, "Permits:  {} active", status.permits.len());
        for permit in &status.permits {
            let footprint = permit
                .footprint
                .map(|bytes| format!("\tusing {}", size(bytes)))
                .unwrap_or_default();
            let _ = writeln!(text, "  {}{footprint}", permit_line(&permit.record));
        }
    }

    Answer {
        text,
        json: json!({
            "machine": {
                "memory_total": status.reading.memory_total,
                "pressure": status.reading.pressure.as_str(),
                "disk_available": status.reading.disk_available,
            },
            "settings": settings_json(spec),
            "budget": {
                "memory": status.budget.memory,
                "memory_reserve": status.budget.memory_reserve,
                "disk": status.budget.disk,
                "disk_reserve": status.budget.disk_reserve,
            },
            "used": { "memory": status.used.memory, "disk": status.used.disk },
            "headroom": {
                "memory": mem_headroom,
                "disk": disk_headroom,
                "speculative_memory": spec_mem_headroom,
                "speculative_disk": spec_disk_headroom,
            },
            "permits": permits_with_footprint_json(status),
        }),
    }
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
    let permits = permits_with_footprint_json(status);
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

fn cost(cost: poet_budget::Cost) -> Json {
    json!({"memory":cost.memory,"disk":cost.disk})
}

pub fn selection(selection: &poet_budget::Selection) -> (Answer, String) {
    use std::hash::{Hash, Hasher};
    let permits: Vec<_> = selection
        .entries
        .iter()
        .map(|entry| permit_json(&entry.record))
        .collect();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    permits.hash(&mut hasher);
    selection.unreadable.hash(&mut hasher);
    let marker = format!("{:016x}", hasher.finish());
    let unreadable: Vec<_> = selection.unreadable.iter().map(|(name, _)| name).collect();
    let json = json!({"marker":marker,"permits":permits,"unreadable":unreadable});
    let mut text = format!("Clear selection {marker}\n");
    for entry in &selection.entries {
        let _ = writeln!(
            text,
            "{} {:?}",
            permit_line(&entry.record),
            entry.record.holder
        );
    }
    for name in unreadable {
        let _ = writeln!(text, "unreadable {name:?}");
    }
    (Answer { text, json }, marker)
}

pub fn inspection(view: &poet_budget::Inspection) -> Answer {
    use poet_budget::{Footprint, Life};
    let mut text = String::new();
    let permits: Vec<_> = view
        .permits
        .iter()
        .map(|p| {
            let life = match p.life {
                Life::Live => "live",
                Life::Ended => "ended",
                Life::Uncertain => "uncertain",
            };
            let (reason, bytes) = match p.footprint {
                Footprint::Bytes(n) => ("measured", Some(n)),
                Footprint::Unsupported => ("unsupported", None),
                Footprint::LookupFailed => ("lookup_failed", None),
                Footprint::Missing => ("missing", None),
                Footprint::Reused => ("reused", None),
                Footprint::Released => ("released", None),
            };
            let _ = writeln!(
                text,
                "{life} {} {reason} {}",
                permit_line(&p.record),
                bytes.map(size).unwrap_or_default()
            );
            json!({"permit":permit_json(&p.record),"state":life,"reading":reason,"footprint":bytes})
        })
        .collect();
    for (name, total) in [
        ("live", view.live),
        ("ended", view.ended),
        ("uncertain", view.uncertain),
    ] {
        let _ = writeln!(
            text,
            "{name}: {} memory, {} disk",
            size(total.memory),
            size(total.disk)
        );
    }
    for name in &view.unreadable {
        let _ = writeln!(
            text,
            "unreadable {name:?}: restore the record or review poet-budget clear --preview"
        );
    }
    Answer {
        text,
        json: json!({"permits":permits,"live":cost(view.live),"ended":cost(view.ended),"uncertain":cost(view.uncertain),"unreadable":view.unreadable}),
    }
}

pub fn preview(p: &poet_budget::Preview) -> Answer {
    let settings = settings_json(&p.settings);
    let json = json!({
        "fits":p.refusal.is_none(),"settings":settings,
        "budget":{"memory":p.budget.memory,"disk":p.budget.disk,"memory_reserve":p.budget.memory_reserve,"disk_reserve":p.budget.disk_reserve},
        "pressure":p.reading.pressure.as_str(),"disk_available":p.reading.disk_available,
        "committed":cost(p.committed),"additional":cost(p.additional),"shortfall":cost(p.shortfall),
        "disk_space_shortfall":p.disk_space_shortfall,"after_release":cost(p.after_release),
        "refusal":p.refusal.as_ref().map(|r|refused(r).json)
    });
    let mut text = p.refusal.as_ref().map_or_else(
        || "fits now, no permit reserved\n".to_string(),
        |r| refused(r).text,
    );
    let _ = writeln!(
        text,
        "settings {settings}, resolved bytes {}",
        json["budget"]
    );
    for key in ["committed", "additional", "shortfall", "after_release"] {
        let _ = writeln!(text, "{key} {}", json[key]);
    }
    let _ = writeln!(
        text,
        "free disk shortfall {}, pressure {}",
        size(p.disk_space_shortfall),
        p.reading.pressure.as_str()
    );
    Answer { text, json }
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
