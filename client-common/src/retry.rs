use std::{marker::PhantomData, pin::Pin, time::Duration};
use tokio::time::{Sleep, sleep};
use tower::{BoxError, retry::Policy};
use tracing::{error, warn};

const MAX_RETRY_EXPONENT: usize = 6;
const BASE_DELAY_MS: u64 = 100;

/// Calculates the exponential delay for a retry attempt.
pub fn retry_delay(attempt_times: usize) -> Duration {
	let exponent = if attempt_times > MAX_RETRY_EXPONENT {
		attempt_times % MAX_RETRY_EXPONENT
	} else {
		attempt_times
	};

	Duration::from_millis((1u64 << exponent) * BASE_DELAY_MS)
}

/// Determines whether a failed client request should be retried.
pub type RetryPredicate<Request, Response> = fn(&Request, &Result<Response, BoxError>) -> bool;

/// Generic Tower retry policy with exponential backoff.
#[derive(Clone, Copy, Debug)]
pub struct RetryPolicyInner<Request, Response> {
	remaining: usize,
	attempt_times: usize,
	retryable: RetryPredicate<Request, Response>,
	marker: PhantomData<fn() -> (Request, Response)>,
}

impl<Request, Response> RetryPolicyInner<Request, Response> {
	/// Creates a policy allowing `retries` additional attempts.
	pub const fn new(retries: usize, retryable: RetryPredicate<Request, Response>) -> Self {
		Self {
			remaining: retries,
			attempt_times: 0,
			retryable,
			marker: PhantomData,
		}
	}
}

impl<Request, Response> Policy<Request, Response, BoxError> for RetryPolicyInner<Request, Response>
where
	Request: Clone,
{
	type Future = Pin<Box<Sleep>>;

	fn retry(&mut self, request: &mut Request, result: &mut Result<Response, BoxError>) -> Option<Self::Future> {
		if !(self.retryable)(request, result) {
			return None;
		}

		if self.remaining == 0 {
			error!(
				target: "infra_http_client::retry",
				attempts = self.attempt_times,
				"client retry exhausted",
			);
			return None;
		}

		self.remaining -= 1;
		self.attempt_times += 1;
		let delay = retry_delay(self.attempt_times);
		warn!(
			target: "infra_http_client::retry",
			attempt = self.attempt_times,
			remaining = self.remaining,
			delay_ms = delay.as_millis(),
			"client retrying",
		);
		Some(Box::pin(sleep(delay)))
	}

	fn clone_request(&mut self, request: &Request) -> Option<Request> {
		Some(request.clone())
	}
}

#[cfg(test)]
mod tests {
	use super::{RetryPolicyInner, retry_delay};
	use std::time::Duration;
	use tower::{BoxError, retry::Policy};

	#[test]
	fn retry_delay_grows_exponentially_until_the_cap() {
		assert_eq!(retry_delay(1), Duration::from_millis(200));
		assert_eq!(retry_delay(2), Duration::from_millis(400));
		assert_eq!(retry_delay(6), Duration::from_millis(6_400));
		assert_eq!(retry_delay(7), Duration::from_millis(200));
	}

	#[tokio::test]
	async fn client_retry_policy_retries_when_predicate_accepts_failure() {
		let mut policy = RetryPolicyInner::<(), ()>::new(1, is_retryable);
		let mut request = ();
		let mut result = Err(BoxError::from(std::io::Error::other("transient")));

		assert!(policy.retry(&mut request, &mut result).is_some());
	}

	fn is_retryable(_: &(), result: &Result<(), BoxError>) -> bool {
		result.is_err()
	}
}
