//! The JSON Schema of the input and of every `--json` output, as `poet-budget schema` prints them.
//! They are written here, next to the printers in `output.rs`, and the tests check real output
//! against them. The input is the config file, `~/.chrysopoet/budget/config.toml`, described as the
//! JSON of its TOML table.

use poet_budget::{Class, Field, Reason};
use serde_json::{json, Map, Value as Json};

use crate::error::CODES;

/// A budget setting as text: a percentage from 0% to 100%, or bytes with an optional binary unit.
/// The same forms `poet_budget::Amount::parse` reads; a test checks that both accept the same
/// samples.
pub const AMOUNT_PATTERN: &str =
    r"^\s*(\+?[0-9]+\s*(B|KiB|MiB|GiB|TiB)?|\+?0*(100|[0-9]{1,2})\s*%)\s*$";

/// The config file: each budget setting, as text or as a number of bytes.
fn config() -> Json {
    let mut properties = Map::new();
    for field in Field::ALL {
        properties.insert(
            field.key().to_string(),
            json!({
                "description": format!(
                    "A size such as \"12GiB\", a percentage of {} such as \"50%\", or a number of bytes. Overridden by POET_BUDGET_{} and --{}.",
                    field.percent_of(),
                    field.key().to_ascii_uppercase(),
                    field.key().replace('_', "-"),
                ),
                "oneOf": [
                    { "type": "string", "pattern": AMOUNT_PATTERN },
                    { "type": "integer", "minimum": 0 },
                ],
            }),
        );
    }
    json!({
        "description": "~/.chrysopoet/budget/config.toml, a TOML file, shown as the JSON of its table. Every key is optional; an unknown key is refused.",
        "type": "object",
        "additionalProperties": false,
        "properties": properties,
    })
}

/// The whole document: the input, the shared definitions, and one schema per output.
pub fn document() -> Json {
    let classes: Vec<&str> = Class::ALL.iter().map(|class| class.as_str()).collect();
    let reasons: Vec<&str> = Reason::ALL.iter().map(|reason| reason.code()).collect();
    let mut document = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "poet-budget JSON interface",
        "description": "The config file poet-budget reads, and every --json output of poet-budget. Each output schema lives under outputs; its definitions are in $defs. A refused admit prints the refusal on standard output and exits 3.",
        "input": { "config": config() },
        "$defs": {
            "bytes": { "type": "integer", "minimum": 0 },
            "permit": { "$ref": "#/$defs/permit_fields", "unevaluatedProperties": false },
            "permit_fields": { "type": "object", "required": ["id", "consumer", "class", "memory", "disk", "holder", "seq"],
                "description": "The fields of a permit, open so an output can add its own; closed by each use.",
                "properties": {
                    "id": { "type": "string", "pattern": "^[a-z0-9]{1,32}$", "description": "The permit's id, for `poet-budget release`." },
                    "consumer": { "type": "string", "description": "Who asked for it." },
                    "class": { "enum": classes, "description": "real work, or speculative work that goes first when memory is short." },
                    "memory": { "$ref": "#/$defs/bytes", "description": "Bytes of memory it holds of the budget." },
                    "disk": { "$ref": "#/$defs/bytes", "description": "Bytes of disk it holds of the budget." },
                    "holder": { "oneOf": [
                        { "type": "object", "required": ["kind", "pid"], "additionalProperties": false,
                          "description": "Held by a process that keeps a lock open; freed when that process ends.",
                          "properties": { "kind": { "const": "lock" }, "pid": { "type": "integer", "minimum": 0 } } },
                        { "type": "object", "required": ["kind", "pid", "started"], "additionalProperties": false,
                          "description": "Bound to a process id and its start time; freed when no process has both.",
                          "properties": { "kind": { "const": "process" }, "pid": { "type": "integer", "minimum": 0 },
                                          "started": { "type": "integer", "minimum": 0, "description": "Microseconds since the Unix epoch." } } },
                    ] },
                    "seq": { "type": "integer", "minimum": 0, "description": "A later permit has a larger number." },
                } },
            "error": { "type": "object", "required": ["error"], "additionalProperties": false,
                "properties": { "error": { "type": "object", "required": ["code", "message"], "additionalProperties": false,
                    "properties": {
                        "code": { "enum": CODES, "description": "Stable. Scripts match this, never the message." },
                        "message": { "type": "string", "description": "For people; its wording may change." },
                    } } } },
        },
        "outputs": {
            "list": { "type": "object", "required": ["budget", "machine", "used", "permits"], "additionalProperties": false,
                "properties": {
                    "budget": { "type": "object", "required": ["memory", "memory_reserve", "disk", "disk_reserve"], "additionalProperties": false,
                        "description": "The budget in bytes on this machine now.",
                        "properties": {
                            "memory": { "$ref": "#/$defs/bytes" }, "memory_reserve": { "$ref": "#/$defs/bytes" },
                            "disk": { "$ref": "#/$defs/bytes" }, "disk_reserve": { "$ref": "#/$defs/bytes" },
                        } },
                    "machine": { "type": "object", "required": ["memory_total", "pressure", "disk_available"], "additionalProperties": false,
                        "properties": {
                            "memory_total": { "$ref": "#/$defs/bytes" },
                            "pressure": { "enum": ["normal", "warn", "critical"] },
                            "disk_available": { "$ref": "#/$defs/bytes", "description": "Free disk an ordinary program may use, without the space the system could purge." },
                        } },
                    "used": { "type": "object", "required": ["memory", "disk"], "additionalProperties": false,
                        "properties": { "memory": { "$ref": "#/$defs/bytes" }, "disk": { "$ref": "#/$defs/bytes" } } },
                    "permits": { "type": "array", "description": "Every live permit, oldest first.",
                        "items": { "$ref": "#/$defs/permit_fields",
                            "properties": { "footprint": { "oneOf": [ { "$ref": "#/$defs/bytes" }, { "type": "null" } ],
                                "description": "The memory the system charges to the holding process, when it can be read." } },
                            "unevaluatedProperties": false } },
                } },
            "admit": { "oneOf": [
                { "type": "object", "required": ["admitted", "permit"], "additionalProperties": false,
                  "properties": { "admitted": { "const": true }, "permit": { "$ref": "#/$defs/permit" } } },
                { "type": "object", "required": ["admitted", "reason", "message", "to_drop"], "additionalProperties": false,
                  "description": "Refused; exit code 3.",
                  "properties": {
                      "admitted": { "const": false },
                      "reason": { "enum": reasons, "description": "Stable. Scripts match this, never the message." },
                      "message": { "type": "string" },
                      "to_drop": { "type": "array", "items": { "$ref": "#/$defs/permit" },
                          "description": "The permits whose release would let the request in, newest first. Empty when dropping would not help." },
                  } },
            ] },
            "release": { "type": "object", "required": ["released"], "additionalProperties": false,
                "properties": { "released": { "type": "string", "description": "The id of the permit removed." } } },
            "clear": { "type": "object", "required": ["removed"], "additionalProperties": false,
                "properties": { "removed": { "type": "integer", "minimum": 0, "description": "How many permits were removed." } } },
            "error": { "$ref": "#/$defs/error" },
        },
    });
    let list = &document["outputs"]["list"]["properties"];
    let cost = &list["used"];
    let unreadable = json!({"type":"array","items":{"type":"string"}});
    let inspect = json!({"type":"object","additionalProperties":false,
        "required":["live","ended","uncertain","unreadable","permits"],
        "properties":{"live":cost,"ended":cost,"uncertain":cost,"unreadable":unreadable,
            "permits":{"type":"array","items":{"type":"object","additionalProperties":false,
                "required":["permit","state","reading","footprint"],
                "properties":{"permit":{"$ref":"#/$defs/permit"},"state":{"enum":["live","ended","uncertain"]},
                    "reading":{"enum":["measured","unsupported","lookup_failed","missing","reused","released"]},
                    "footprint":{"oneOf":[{"type":"null"},{"$ref":"#/$defs/bytes"}]}}}}}});
    let preview = json!({"type":"object","additionalProperties":false,
        "required":["fits","settings","budget","pressure","disk_available","committed","additional","shortfall","disk_space_shortfall","after_release","refusal"],
        "properties":{"fits":{"type":"boolean"},"settings":config(),"budget":list["budget"],
            "pressure":list["machine"]["properties"]["pressure"],"disk_available":{"$ref":"#/$defs/bytes"},
            "committed":cost,"additional":cost,"shortfall":cost,"after_release":cost,
            "disk_space_shortfall":{"$ref":"#/$defs/bytes"},
            "refusal":{"oneOf":[{"type":"null"},document["outputs"]["admit"]["oneOf"][1]]}}});
    let status = json!({
        "type": "object",
        "required": ["machine", "settings", "budget", "used", "headroom", "permits"],
        "additionalProperties": false,
        "properties": {
            "machine": list["machine"],
            "settings": config(),
            "budget": list["budget"],
            "used": list["used"],
            "headroom": {
                "type": "object",
                "required": ["memory", "disk", "speculative_memory", "speculative_disk"],
                "additionalProperties": false,
                "description": "Remaining budget headroom in bytes, for real and speculative work.",
                "properties": {
                    "memory": { "$ref": "#/$defs/bytes" },
                    "disk": { "$ref": "#/$defs/bytes" },
                    "speculative_memory": { "$ref": "#/$defs/bytes" },
                    "speculative_disk": { "$ref": "#/$defs/bytes" },
                }
            },
            "permits": list["permits"],
        }
    });
    document["outputs"]["status"] = status;
    document["outputs"]["inspect"] = inspect;
    document["outputs"]["admit_preview"] = preview;
    document["outputs"]["clear_preview"] = json!({"type":"object","additionalProperties":false,
        "required":["marker","permits","unreadable"],"properties":{
            "marker":{"type":"string","pattern":"^[a-f0-9]{16}$"},"unreadable":unreadable,
            "permits":{"type":"array","items":{"$ref":"#/$defs/permit"}}}});
    document
}
