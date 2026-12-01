use crate::{Request, Response, TransportError, retry::RetryPolicyInner};
use http::StatusCode;
use std::{
	future::Future,
	pin::Pin,
	task::{Context, Poll},
	time::Duration,
};
use tower::{BoxError, Layer, Service, ServiceBuilder, retry::Policy};

/// Number of additional attempts made by the default retry policy.
pub const DEFAULT_RETRY_TIMES: usize = 5;
/// Maximum duration allowed for one transport attempt.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Retries transient transport failures for retryable requests.
#[derive(Clone, Debug)]
pub struct RetryPolicy {
	inner: RetryPolicyInner<Request, Response>,
}

impl Default for RetryPolicy {
	fn default() -> Self {
		Self::new(DEFAULT_RETRY_TIMES)
	}
}

impl RetryPolicy {
	/// Creates a policy allowing `retries` additional attempts.
	pub const fn new(retries: usize) -> Self {
		Self {
			inner: RetryPolicyInner::new(retries, is_retryable_request),
		}
	}
}

impl Policy<Request, Response, BoxError> for RetryPolicy {
	type Future = <RetryPolicyInner<Request, Response> as Policy<Request, Response, BoxError>>::Future;

	fn retry(&mut self, request: &mut Request, result: &mut Result<Response, BoxError>) -> Option<Self::Future> {
		self.inner.retry(request, result)
	}

	fn clone_request(&mut self, request: &Request) -> Option<Request> {
		self.inner.clone_request(request)
	}
}

fn is_retryable_request(request: &Request, result: &Result<Response, BoxError>) -> bool {
	request.is_retryable() && is_retryable_result(result)
}

/// Wraps a transport with timeout, transient retries, and request tracing.
pub fn reliable_transport<T>(transport: T) -> impl crate::IntoBoxTransport
where
	T: Service<Request, Response = Response, Error = TransportError> + Clone + Send + Sync + 'static,
	T::Future: Future<Output = Result<Response, TransportError>> + Send + 'static,
{
	ServiceBuilder::new()
		.map_err(box_error_to_transport_error)
		.retry(RetryPolicy::default())
		.timeout(REQUEST_TIMEOUT)
		.layer(TraceLayer)
		.service(transport)
}

/// Layer that records request method, path, status, and latency.
#[derive(Clone, Copy, Debug, Default)]
pub struct TraceLayer;

impl<S> Layer<S> for TraceLayer {
	type Service = TraceService<S>;

	fn layer(&self, inner: S) -> Self::Service {
		TraceService { inner }
	}
}

/// Service implementation used by [`TraceLayer`].
#[derive(Clone, Debug)]
pub struct TraceService<S> {
	inner: S,
}

impl<S> Service<Request> for TraceService<S>
where
	S: Service<Request, Response = Response> + Send,
	S::Future: Send + 'static,
	S::Error: Send + 'static,
{
	type Error = S::Error;
	type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send + 'static>>;
	type Response = Response;

	fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
		self.inner.poll_ready(context)
	}

	fn call(&mut self, request: Request) -> Self::Future {
		let method = request.method().clone();
		let path = request.path().to_owned();
		let started = std::time::Instant::now();
		let future = self.inner.call(request);

		Box::pin(async move {
			let result = future.await;
			let status = result.as_ref().ok().map(Response::status);
			tracing::debug!(target: "infra_http_client::retry", method = %method, path = %path, status = ?status, latency_ms = started.elapsed().as_secs_f64() * 1000.0, "Http client request");
			result
		})
	}
}

fn is_retryable_result(result: &Result<Response, BoxError>) -> bool {
	match result {
		Ok(response) => is_retryable_status(response.status()),
		Err(error) => {
			if error.is::<tower::timeout::error::Elapsed>() {
				return true;
			}
			error
				.downcast_ref::<TransportError>()
				.is_some_and(is_retryable_transport_error)
		}
	}
}

fn is_retryable_transport_error(error: &TransportError) -> bool {
	matches!(error, TransportError::Unavailable { .. } | TransportError::Timeout)
		|| matches!(error, TransportError::HttpStatus { status, .. } if is_retryable_status(*status))
}

fn is_retryable_status(status: StatusCode) -> bool {
	status == StatusCode::REQUEST_TIMEOUT || status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

fn box_error_to_transport_error(error: BoxError) -> TransportError {
	if error.is::<tower::timeout::error::Elapsed>() {
		return TransportError::Timeout;
	}
	match error.downcast::<TransportError>() {
		Ok(error) => *error,
		Err(error) => TransportError::Unavailable {
			reason: error.to_string(),
		},
	}
}
