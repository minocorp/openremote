use std::io::Cursor;

use ::pipewire as pw;
use pw::spa::pod::{Object, Pod, Value, serialize::PodSerializer};

use crate::error::LinuxError;

pub(super) fn serialize(object: Object) -> Result<Vec<u8>, LinuxError> {
    PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(object))
        .map(|(cursor, _)| cursor.into_inner())
        .map_err(|error| LinuxError::failed("pipewire parameter", format!("{error:?}")))
}

pub(super) fn serialize_all(objects: Vec<Object>) -> Result<Vec<Vec<u8>>, LinuxError> {
    objects.into_iter().map(serialize).collect()
}

pub(super) fn pods(serialized: &[Vec<u8>]) -> Result<Vec<&Pod>, LinuxError> {
    serialized
        .iter()
        .map(|bytes| {
            Pod::from_bytes(bytes).ok_or(LinuxError::Failed("pipewire parameter", "malformed".into()))
        })
        .collect()
}
