//! Minimal input shared by the observed Claude Code and Codex command hooks.
//! Ignore unrelated host metadata without retaining or rendering it.
// @see docs/specs/410-agent-tools/spec.md [FR-3]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]

use std::fmt;
use std::marker::PhantomData;

use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer};
use zeroize::Zeroizing;

/// Upper bound for the complete UTF-8 envelope, including whitespace.
pub const EVENT_LIMIT: usize = 1024 * 1024;

// @see docs/specs/410-agent-tools/spec.md [FR-3]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
/// Return only a proposed Bash command from a single PreToolUse event. Any other
/// event or decoding error is a refusal. The caller must still check the command.
pub fn command(input: &[u8]) -> Option<Zeroizing<String>> {
    if input.len() > EVENT_LIMIT {
        return None;
    }
    let text = std::str::from_utf8(input).ok()?;
    let Object(event) = serde_json::from_str::<Object<Event>>(text).ok()?;
    if *event.hook_event_name != "PreToolUse" || *event.tool_name != "Bash" {
        return None;
    }
    Some(event.tool_input.0.command)
}

#[derive(Deserialize)]
struct Event {
    #[serde(deserialize_with = "wiped_text")]
    hook_event_name: Zeroizing<String>,
    #[serde(deserialize_with = "wiped_text")]
    tool_name: Zeroizing<String>,
    tool_input: Object<Input>,
}

#[derive(Deserialize)]
struct Input {
    #[serde(deserialize_with = "wiped_text")]
    command: Zeroizing<String>,
}

fn wiped_text<'de, D: Deserializer<'de>>(decoder: D) -> Result<Zeroizing<String>, D::Error> {
    String::deserialize(decoder).map(Zeroizing::new)
}

// Derived structs reject duplicate known fields, but also accept positional
// arrays by default. Both levels of a hook event must be named JSON objects.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Fields<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = Object<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a hook object")
            }

            fn visit_map<M: MapAccess<'de>>(self, fields: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(fields)).map(Object)
            }
        }

        decoder.deserialize_map(Fields(PhantomData))
    }
}
