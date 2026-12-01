use bytes::Bytes;
use http::StatusCode;
use serde::{Deserialize, Deserializer, de::Visitor};
use serde_json::value::RawValue;

/// Raw HTTP response data shared by typed clients.
#[derive(Clone, Debug)]
pub struct Response {
	status: StatusCode,
	body: Bytes,
}

impl Response {
	/// Creates a response from an HTTP status and raw body bytes.
	pub fn new(status: StatusCode, body: Bytes) -> Self {
		Self { status, body }
	}

	/// Returns the HTTP status code.
	pub fn status(&self) -> StatusCode {
		self.status
	}

	/// Returns the raw response body.
	pub fn body(&self) -> &Bytes {
		&self.body
	}
}

/// Standard application response envelope with an untyped raw payload.
#[derive(Debug, Deserialize)]
pub struct Envelope {
	/// Application result code.
	pub code: String,
	/// Application result message.
	pub msg: String,
	/// Optional raw application payload.
	#[serde(default)]
	pub data: EnvelopeData,
}

/// Presence state of an envelope payload.
#[derive(Debug, Default)]
pub enum EnvelopeData {
	#[default]
	/// The payload field was omitted.
	Missing,
	/// The payload field was explicitly null.
	Null,
	/// The payload field contains raw JSON.
	Value(Box<RawValue>),
}

impl<'de> Deserialize<'de> for EnvelopeData {
	fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
	where
		D: Deserializer<'de>,
	{
		struct EnvelopeDataVisitor;
		impl<'de> Visitor<'de> for EnvelopeDataVisitor {
			type Value = EnvelopeData;

			fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
				formatter.write_str("a nullable raw JSON value")
			}

			fn visit_none<E>(self) -> Result<Self::Value, E>
			where
				E: serde::de::Error,
			{
				Ok(EnvelopeData::Null)
			}

			fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
			where
				D: Deserializer<'de>,
			{
				Box::<RawValue>::deserialize(deserializer).map(EnvelopeData::Value)
			}
		}
		deserializer.deserialize_option(EnvelopeDataVisitor)
	}
}

/// Decodes an application envelope without interpreting its application code.
pub fn decode_envelope(body: &[u8]) -> Result<Envelope, serde_json::Error> {
	serde_json::from_slice(body)
}
