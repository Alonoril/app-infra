use crate::{
	BoxTransport, EnvelopeData, EnvelopeError, IntoBoxTransport, Request, Response, TransportError, decode_envelope,
};
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use std::sync::{Arc, Mutex};
use tower::{
	Layer, ServiceBuilder, ServiceExt,
	layer::util::{Identity, Stack},
};

/// Cloneable raw client shared by typed API clients.
#[derive(Clone)]
pub struct HttpClient {
	inner: Arc<Mutex<BoxTransport>>,
}

/// Builder for a common Tower transport stack.
pub struct HttpClientBuilder<L> {
	client_builder: ServiceBuilder<L>,
}

impl HttpClient {
	/// Creates a builder without transport layers.
	pub fn builder() -> HttpClientBuilder<Identity> {
		HttpClientBuilder {
			client_builder: ServiceBuilder::new(),
		}
	}

	/// Creates a client backed by a cloneable Tower transport.
	pub fn from_transport(transport: impl IntoBoxTransport) -> Self {
		Self {
			inner: Arc::new(Mutex::new(transport.into_box_transport())),
		}
	}

	/// Sends a request and returns its raw response.
	pub async fn send(&self, request: Request) -> Result<Response, TransportError> {
		let transport = self
			.inner
			.lock()
			.unwrap_or_else(|poisoned| poisoned.into_inner())
			.clone();
		transport.oneshot(request).await
	}

	/// Sends a request and decodes the complete response body as JSON.
	pub async fn execute<T: DeserializeOwned>(&self, request: Request) -> Result<T, EnvelopeError> {
		self.execute_enveloped(request, "000000").await
	}

	/// Sends a request and decodes the complete response body as JSON.
	pub async fn execute_json<T: DeserializeOwned>(&self, request: Request) -> Result<T, TransportError> {
		let response = self.send(request).await?;
		serde_json::from_slice(response.body()).map_err(|error| TransportError::Unavailable {
			reason: format!("failed to decode JSON response: {error}"),
		})
	}

	/// Executes a request using a standard application envelope.
	pub async fn execute_enveloped<T: DeserializeOwned>(
		&self,
		request: Request,
		success_code: &str,
	) -> Result<T, EnvelopeError> {
		let envelope = self.send_decode_envelope(request, success_code).await?;
		let payload = envelope.data.ok_or_else(|| EnvelopeError::Protocol {
			status: envelope.status,
			reason: "successful response omitted required data".to_owned(),
		})?;
		serde_json::from_str(payload.get()).map_err(|error| EnvelopeError::Decode {
			reason: bounded_diagnostic(error.to_string()),
		})
	}

	/// Executes a request whose enveloped payload may be null.
	pub async fn execute_optional<T: DeserializeOwned>(&self, request: Request) -> Result<Option<T>, EnvelopeError> {
		self.execute_optional_enveloped(request, "000000").await
	}

	/// Executes a request whose enveloped payload may be null with an explicit success code.
	pub async fn execute_optional_enveloped<T: DeserializeOwned>(
		&self,
		request: Request,
		success_code: &str,
	) -> Result<Option<T>, EnvelopeError> {
		let decode_fn = |payload: Box<RawValue>| {
			serde_json::from_str(payload.get()).map_err(|error| EnvelopeError::Decode {
				reason: bounded_diagnostic(error.to_string()),
			})
		};

		let envelope = self.send_decode_envelope(request, success_code).await?;
		envelope.data.map(decode_fn).transpose()
	}

	async fn send_decode_envelope(
		&self,
		request: Request,
		success_code: &str,
	) -> Result<ValidatedEnvelope, EnvelopeError> {
		let response = self.send(request).await?;
		let status = response.status();
		let envelope = decode_envelope(response.body()).map_err(|error| EnvelopeError::Decode {
			reason: bounded_diagnostic(error.to_string()),
		})?;

		if envelope.code != success_code {
			return Err(EnvelopeError::Api {
				status,
				code: envelope.code,
				message: bounded_diagnostic(envelope.msg),
			});
		}

		if !status.is_success() {
			return Err(EnvelopeError::Protocol {
				status,
				reason: "HTTP failure carried a success application code".to_owned(),
			});
		}

		let data = match envelope.data {
			EnvelopeData::Missing => {
				return Err(EnvelopeError::Decode {
					reason: "successful response omitted required data".to_owned(),
				});
			}
			EnvelopeData::Null => None,
			EnvelopeData::Value(payload) => Some(payload),
		};
		Ok(ValidatedEnvelope { status, data })
	}
}

struct ValidatedEnvelope {
	status: http::StatusCode,
	data: Option<Box<RawValue>>,
}

fn bounded_diagnostic(mut message: String) -> String {
	const MAX_DIAGNOSTIC_BYTES: usize = 1024;
	if message.len() <= MAX_DIAGNOSTIC_BYTES {
		return message;
	}
	let mut boundary = MAX_DIAGNOSTIC_BYTES - 3;
	while !message.is_char_boundary(boundary) {
		boundary -= 1;
	}
	message.truncate(boundary);
	message.push_str("...");
	message
}

impl<L> HttpClientBuilder<L> {
	/// Adds a Tower layer to the transport stack.
	pub fn layer<M>(self, layer: M) -> HttpClientBuilder<Stack<M, L>> {
		HttpClientBuilder {
			client_builder: self.client_builder.layer(layer),
		}
	}

	/// Builds a client from the configured transport and layers.
	pub fn transport<T>(self, transport: T) -> HttpClient
	where
		L: Layer<T>,
		L::Service: IntoBoxTransport,
	{
		HttpClient::from_transport(self.client_builder.service(transport))
	}
}
