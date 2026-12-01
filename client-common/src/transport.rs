use crate::{Request, Response, TransportError};
use reqwest::Client;
use std::{
	future::Future,
	pin::Pin,
	task::{Context, Poll},
};
use tower::{Service, util::BoxCloneService};
use url::Url;

/// Cloneable Tower transport for the common request and response types.
pub type BoxTransport = BoxCloneService<Request, Response, TransportError>;

/// Converts a compatible Tower service into a boxed common transport.
pub trait IntoBoxTransport {
	/// Boxes this service for use by a typed client.
	fn into_box_transport(self) -> BoxTransport;
}

impl<T> IntoBoxTransport for T
where
	T: Service<Request, Response = Response, Error = TransportError> + Clone + Send + 'static,
	T::Future: Future<Output = Result<Response, TransportError>> + Send + 'static,
{
	fn into_box_transport(self) -> BoxTransport {
		BoxCloneService::new(self)
	}
}

/// HTTP transport with a configurable API root.
#[derive(Clone)]
pub struct HttpTransport {
	client: Client,
	base_url: Url,
}

impl HttpTransport {
	/// Creates a transport rooted at the origin path.
	pub fn new(base_url: Url, api_root: impl AsRef<str>) -> Result<Self, TransportError> {
		Self::with_api_root(Client::new(), base_url, api_root)
	}

	/// Creates a transport using a caller-provided client and the default API root.
	pub fn with_client(client: Client, base_url: Url, api_root: impl AsRef<str>) -> Result<Self, TransportError> {
		Self::with_api_root(client, base_url, api_root)
	}

	/// Creates a transport using a caller-provided client and API root.
	pub fn with_api_root(client: Client, base_url: Url, api_root: impl AsRef<str>) -> Result<Self, TransportError> {
		if !matches!(base_url.scheme(), "http" | "https") {
			return Err(invalid_request("base URL must use HTTP or HTTPS"));
		}
		if base_url.host_str().is_none() {
			return Err(invalid_request("base URL must include a host"));
		}
		if !base_url.username().is_empty() || base_url.password().is_some() {
			return Err(invalid_request("base URL must not contain credentials"));
		}
		if base_url.query().is_some() || base_url.fragment().is_some() {
			return Err(invalid_request("base URL must not contain query or fragment"));
		}
		if !matches!(base_url.path(), "" | "/") {
			return Err(invalid_request("base URL path must be the origin root"));
		}

		let api_root = api_root.as_ref();
		let root = if api_root.is_empty() { "/" } else { api_root };
		let base_url = base_url
			.join(root)
			.map_err(|error| invalid_request(format!("failed to set API root: {error}")))?;
		Ok(Self { client, base_url })
	}

	fn request_url(&self, path: &str) -> Result<Url, TransportError> {
		if path.starts_with('/') || path.contains('?') || path.contains('#') {
			return Err(invalid_request(
				"request path must be relative and must not contain query or fragment syntax",
			));
		}
		if path.split('/').any(is_dot_segment) {
			return Err(invalid_request("request path must not contain dot path segments"));
		}
		let joined = self
			.base_url
			.join(path)
			.map_err(|error| invalid_request(format!("invalid request path: {error}")))?;
		if joined.scheme() != self.base_url.scheme()
			|| joined.host_str() != self.base_url.host_str()
			|| joined.port_or_known_default() != self.base_url.port_or_known_default()
			|| !joined.path().starts_with(self.base_url.path())
		{
			return Err(invalid_request(
				"request path must stay within the transport origin and root",
			));
		}
		Ok(joined)
	}
}

impl Service<Request> for HttpTransport {
	type Error = TransportError;
	type Future = Pin<Box<dyn Future<Output = Result<Response, Self::Error>> + Send + 'static>>;
	type Response = Response;

	fn poll_ready(&mut self, _context: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
		Poll::Ready(Ok(()))
	}

	fn call(&mut self, request: Request) -> Self::Future {
		let client = self.client.clone();
		let (method, path, query_pairs, body) = request.into_parts();
		let url = self.request_url(&path);
		Box::pin(async move {
			let mut url = url?;
			for (key, value) in &query_pairs {
				url.query_pairs_mut().append_pair(key, value);
			}
			let mut builder = client
				.request(method, url)
				.header(reqwest::header::ACCEPT, "application/json");
			if let Some(body) = body {
				builder = builder
					.header(reqwest::header::CONTENT_TYPE, "application/json")
					.body(body);
			}
			let request = builder
				.build()
				.map_err(|error| invalid_request(format!("failed to build HTTP request: {error}")))?;
			let response = client
				.execute(request)
				.await
				.map_err(|error| unavailable(format!("HTTP request failed: {error}")))?;
			let status = response.status();
			let body = response
				.bytes()
				.await
				.map_err(|error| unavailable(format!("failed to read HTTP response: {error}")))?;
			Ok(Response::new(status, body))
		})
	}
}

fn is_dot_segment(segment: &str) -> bool {
	let mut decoded = [0_u8; 2];
	let mut decoded_len = 0;
	let bytes = segment.as_bytes();
	let mut index = 0;
	while index < bytes.len() {
		let byte = if bytes[index] == b'%' {
			if index + 2 >= bytes.len() {
				return false;
			}
			let Some(high) = hex_value(bytes[index + 1]) else {
				return false;
			};
			let Some(low) = hex_value(bytes[index + 2]) else {
				return false;
			};
			index += 3;
			high << 4 | low
		} else {
			let byte = bytes[index];
			index += 1;
			byte
		};
		if decoded_len == decoded.len() {
			return false;
		}
		decoded[decoded_len] = byte;
		decoded_len += 1;
	}
	(decoded_len == 1 && decoded[0] == b'.') || (decoded_len == 2 && decoded == *b"..")
}

fn hex_value(byte: u8) -> Option<u8> {
	match byte {
		b'0'..=b'9' => Some(byte - b'0'),
		b'a'..=b'f' => Some(byte - b'a' + 10),
		b'A'..=b'F' => Some(byte - b'A' + 10),
		_ => None,
	}
}
fn invalid_request(reason: impl Into<String>) -> TransportError {
	TransportError::InvalidRequest { reason: reason.into() }
}
fn unavailable(reason: impl Into<String>) -> TransportError {
	TransportError::Unavailable { reason: reason.into() }
}
