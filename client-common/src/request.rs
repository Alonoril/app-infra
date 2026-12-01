use bytes::Bytes;
use http::Method;

/// HTTP request data shared by typed clients.
#[derive(Clone, Debug)]
pub struct Request {
	method: Method,
	path: String,
	query_pairs: Vec<(String, String)>,
	body: Option<Bytes>,
	retryable: bool,
}

impl Request {
	/// Creates a request with no query parameters or body.
	pub fn new(method: Method, path: impl Into<String>) -> Self {
		Self {
			method,
			path: path.into(),
			query_pairs: Vec::new(),
			body: None,
			retryable: true,
		}
	}

	/// Appends one query parameter while preserving insertion order.
	pub fn with_query_pair(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
		self.query_pairs.push((key.into(), value.into()));
		self
	}

	/// Sets the request body bytes.
	pub fn with_body(mut self, body: Bytes) -> Self {
		self.body = Some(body);
		self
	}

	/// Marks whether reliability middleware may retry this request.
	pub fn with_retryable(mut self, retryable: bool) -> Self {
		self.retryable = retryable;
		self
	}

	/// Returns the HTTP method.
	pub fn method(&self) -> &Method {
		&self.method
	}

	/// Returns the relative endpoint path.
	pub fn path(&self) -> &str {
		&self.path
	}

	/// Returns query parameters in insertion order.
	pub fn query_pairs(&self) -> &[(String, String)] {
		&self.query_pairs
	}

	/// Returns the optional request body.
	pub fn body(&self) -> Option<&Bytes> {
		self.body.as_ref()
	}

	/// Returns whether reliability middleware may retry this request.
	pub fn is_retryable(&self) -> bool {
		self.retryable
	}

	pub(crate) fn into_parts(self) -> (Method, String, Vec<(String, String)>, Option<Bytes>) {
		(self.method, self.path, self.query_pairs, self.body)
	}
}
