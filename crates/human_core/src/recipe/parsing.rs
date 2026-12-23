use super::{HumanRecipe, RecipeLimits};
use crate::{ErrorCode, HumanError, HumanResult, error::pointer_child};
use serde::de::{self, DeserializeSeed, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::{
    cell::{Cell, RefCell},
    fmt,
};

struct State<'a> {
    limits: &'a RecipeLimits,
    count: Cell<usize>,
    error: RefCell<Option<HumanError>>,
}

struct Node<'a, 'b> {
    state: &'a State<'b>,
    pointer: String,
    depth: usize,
}

impl Node<'_, '_> {
    fn fail<E: de::Error>(&self, code: ErrorCode, message: impl Into<String>) -> E {
        let error = HumanError::new(code, &self.pointer, message);
        let message = error.to_string();
        *self.state.error.borrow_mut() = Some(error);
        E::custom(message)
    }

    fn child(&self, key: impl ToString) -> Node<'_, '_> {
        Node {
            state: self.state,
            pointer: pointer_child(&self.pointer, key),
            depth: self.depth + 1,
        }
    }
}

impl<'de> DeserializeSeed<'de> for Node<'_, '_> {
    type Value = Value;
    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        self.state.count.set(self.state.count.get() + 1);
        if self.depth > self.state.limits.depth
            || self.state.count.get() > self.state.limits.entries
        {
            return Err(self.fail(
                ErrorCode::HumanResourceLimit,
                "recipe depth or entry limit exceeded",
            ));
        }
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Node<'_, '_> {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a bounded JSON value")
    }
    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Value, E> {
        serde_json::Number::from_f64(value)
            .map(Value::Number)
            .ok_or_else(|| self.fail(ErrorCode::HumanRange, "number must be finite"))
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_string<E: de::Error>(self, value: String) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_none<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = access.next_element_seed(self.child(values.len()))? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some(key) = access.next_key::<String>()? {
            if values.contains_key(&key) {
                return Err(self
                    .child(&key)
                    .fail(ErrorCode::HumanDuplicateKey, "duplicate JSON object key"));
            }
            let value = access.next_value_seed(self.child(&key))?;
            values.insert(key, value);
        }
        Ok(Value::Object(values))
    }
}

/// The JSON of a recipe or of a part of one, within the limits.
pub(super) fn value(text: &str, limits: &RecipeLimits) -> HumanResult<Value> {
    if text.len() > limits.bytes {
        return Err(HumanError::new(
            ErrorCode::HumanResourceLimit,
            "",
            "recipe byte limit exceeded",
        ));
    }
    let state = State {
        limits,
        count: Cell::new(0),
        error: RefCell::new(None),
    };
    let mut deserializer = serde_json::Deserializer::from_str(text);
    Node {
        state: &state,
        pointer: String::new(),
        depth: 0,
    }
    .deserialize(&mut deserializer)
    .and_then(|value| deserializer.end().map(|()| value))
    .map_err(|error| {
        state
            .error
            .into_inner()
            .unwrap_or_else(|| HumanError::new(ErrorCode::HumanSyntax, "", error.to_string()))
    })
}

pub(super) fn parse(text: &str, limits: &RecipeLimits) -> HumanResult<HumanRecipe> {
    read(value(text, limits)?)
}

pub(super) fn read(value: Value) -> HumanResult<HumanRecipe> {
    serde_path_to_error::deserialize(value.into_deserializer()).map_err(|error| {
        let mut pointer = String::new();
        for segment in error.path() {
            match segment {
                serde_path_to_error::Segment::Seq { index } => {
                    pointer = pointer_child(&pointer, index)
                }
                serde_path_to_error::Segment::Map { key } => pointer = pointer_child(&pointer, key),
                _ => {}
            }
        }
        let mut message = error.inner().to_string();
        // Earlier releases had these slots. The `face` section replaces them.
        if let Some(slot) = ["eyes", "eyebrows", "eyelashes", "teeth", "tongue"]
            .into_iter()
            .find(|slot| message.starts_with(&format!("unknown variant `{slot}`")))
        {
            message = format!(
                "the slot `{slot}` is not available: the `face` section builds the eyes, eyelashes, eyebrows, teeth and tongue"
            );
        }
        let code = if let Some(field) = message
            .strip_prefix("unknown field `")
            .and_then(|s| s.split('`').next())
        {
            if !pointer.ends_with(&format!("/{}", field.replace('~', "~0").replace('/', "~1"))) {
                pointer = pointer_child(&pointer, field);
            }
            ErrorCode::HumanUnknownField
        } else if message.contains("HUMAN_INVALID_ID") {
            ErrorCode::HumanInvalidId
        } else {
            ErrorCode::HumanStructure
        };
        HumanError::new(code, pointer, message)
    })
}

pub(crate) fn check_bounds(text: &str, limits: &RecipeLimits) -> HumanResult<()> {
    parse(text, limits).map(|_| ())
}
