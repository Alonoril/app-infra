use crate::{EnvelopeError, EnvelopeResult, HttpClient, HttpTransport, reliable_transport};
use url::Url;

/// Common interface for statically layered providers.
pub trait ProviderLayer<P> {
	/// Provider produced by this layer.
	type Provider;
	/// Applies this layer to an inner provider.
	fn layer(&self, inner: P) -> Self::Provider;
}

/// Root provider that owns a shared client value.
#[derive(Clone)]
pub struct RootProvider {
	client: HttpClient,
}

impl RootProvider {
	/// Creates a root provider from a client value.
	pub const fn new(client: HttpClient) -> Self {
		Self { client }
	}

	/// Returns the owned client reference.
	pub const fn client(&self) -> &HttpClient {
		&self.client
	}
}

impl Provider for RootProvider {
	fn root(&self) -> &RootProvider {
		self
	}
}

impl<P> Provider for std::sync::Arc<P>
where
	P: Provider,
{
	fn root(&self) -> &RootProvider {
		self.as_ref().root()
	}
}

/// Provider layer that returns its input unchanged.
#[derive(Clone, Copy, Debug, Default)]
pub struct Identity;

impl<P> ProviderLayer<P> for Identity {
	type Provider = P;

	fn layer(&self, inner: P) -> Self::Provider {
		inner
	}
}

/// Static composition of an outer and inner provider layer.
#[derive(Clone, Debug)]
pub struct Stack<Outer, Inner> {
	outer: Outer,
	inner: Inner,
}

impl<Outer, Inner> Stack<Outer, Inner> {
	/// Creates a provider layer stack.
	pub const fn new(outer: Outer, inner: Inner) -> Self {
		Self { outer, inner }
	}
}

impl<P, Outer, Inner> ProviderLayer<P> for Stack<Outer, Inner>
where
	Inner: ProviderLayer<P>,
	Outer: ProviderLayer<Inner::Provider>,
{
	type Provider = Outer::Provider;

	fn layer(&self, provider: P) -> Self::Provider {
		self.outer.layer(self.inner.layer(provider))
	}
}

/// Common interface implemented by every indexer provider layer.
pub trait Provider: Clone + Send + Sync + 'static {
	/// Returns the root provider that owns the HTTP client pipeline.
	fn root(&self) -> &RootProvider;
}

/// Static builder for root and layered indexer providers.
#[derive(Clone, Debug)]
pub struct ProviderBuilder<L = Identity> {
	layer: L,
}

impl Default for ProviderBuilder<Identity> {
	fn default() -> Self {
		Self::new()
	}
}
impl ProviderBuilder<Identity> {
	pub const fn new() -> Self {
		Self { layer: Identity }
	}
}

impl<L> ProviderBuilder<L> {
	/// Adds an outer static provider layer.
	pub fn layer<X>(self, layer: X) -> ProviderBuilder<Stack<X, L>> {
		ProviderBuilder {
			layer: Stack::new(layer, self.layer),
		}
	}

	/// Applies the provider layers to a caller-supplied indexer client.
	pub fn connect_client(self, client: HttpClient) -> <L as ProviderLayer<RootProvider>>::Provider
	where
		L: ProviderLayer<RootProvider>,
		<L as ProviderLayer<RootProvider>>::Provider: Provider,
	{
		self.layer.layer(RootProvider::new(client))
	}

	/// Connects to an HTTP(S) indexer origin using the common reliability stack.
	pub fn connect_http(
		self,
		origin: impl AsRef<str>,
		api_root: impl AsRef<str>,
	) -> EnvelopeResult<<L as ProviderLayer<RootProvider>>::Provider>
	where
		L: ProviderLayer<RootProvider>,
		<L as ProviderLayer<RootProvider>>::Provider: Provider,
	{
		let url = Url::parse(origin.as_ref()).map_err(|error| EnvelopeError::InvalidUrl {
			reason: error.to_string(),
		})?;
		let transport = HttpTransport::new(url, api_root).map_err(|error| EnvelopeError::InvalidUrl {
			reason: error.to_string(),
		})?;
		Ok(self.connect_client(HttpClient::builder().transport(reliable_transport(transport))))
	}
}
