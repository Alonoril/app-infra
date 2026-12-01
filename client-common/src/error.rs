use http::StatusCode;
use thiserror::Error;

/// Failures produced while sending a client request.
#[derive(Clone, Debug, Error)]
pub enum TransportError {
	/// The request could not be represented by the transport.
	#[error("invalid client request: {reason}")]
	InvalidRequest { reason: String },
	/// The remote service could not be reached or the response could not be read.
	#[error("transport unavailable: {reason}")]
	Unavailable { reason: String },
	/// One transport attempt exceeded its configured deadline.
	#[error("client request timed out")]
	Timeout,
	/// A transport surfaced an HTTP status as an error rather than a response.
	#[error("HTTP status {status}: {body}")]
	HttpStatus { status: StatusCode, body: String },
	/// A custom Tower transport failed.
	#[error("custom client transport error: {reason}")]
	Custom { reason: String },
}

/// Errors raised while validating a standard application response envelope.
#[derive(Clone, Debug, Error)]
pub enum EnvelopeError {
	/// The configured service URL is invalid.
	#[error("invalid URL: {reason}")]
	InvalidUrl { reason: String },
	/// A caller supplied an invalid request or configuration value.
	#[error("invalid client request: {reason}")]
	InvalidRequest { reason: String },
	/// The underlying transport failed.
	#[error(transparent)]
	Transport(#[from] TransportError),
	/// The response envelope or payload could not be decoded.
	#[error("response decode failed: {reason}")]
	Decode { reason: String },
	/// The remote service returned a non-success application code.
	#[error("indexer API error ({status}/{code}): {message}")]
	Api {
		status: StatusCode,
		code: String,
		message: String,
	},
	/// The HTTP status and application envelope contradict each other.
	#[error("protocol error ({status}): {reason}")]
	Protocol { status: StatusCode, reason: String },
}

impl EnvelopeError {
	/// Returns the HTTP status associated with a remote response failure.
	pub fn status(&self) -> Option<StatusCode> {
		match self {
			Self::Api { status, .. } | Self::Protocol { status, .. } => Some(*status),
			Self::InvalidRequest { .. } | Self::Transport(_) | Self::Decode { .. } | Self::InvalidUrl { .. } => None,
		}
	}
}

// /// Result returned by transport construction and raw I/O operations.
// pub type TransportResult<T> = Result<T, TransportError>;

/// Result returned by envelope-aware request execution.
pub type EnvelopeResult<T> = Result<T, EnvelopeError>;
