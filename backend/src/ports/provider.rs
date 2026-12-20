//! Serves the router's Ports under the contract identity the Host admitted this Package under.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use cloudless_package_sdk::{Backend, BackendError, BackendRequest, EventSubscription};
use serde_json::{Value as JsonValue, json};

use super::OWN_CONTRACT;

/// The Port operations whose payload names a contract.
const PORT_OPERATIONS: [&str; 3] = [
    "cloudless.port.command.v1",
    "cloudless.port.query.v1",
    "cloudless.port.event.v1",
];

/// Wraps the router's [`Backend`]. A Port dispatch for this Package's own contract, whose
/// identity is the Package identity from the request's `Initialization`, is handed to the router
/// under [`OWN_CONTRACT`]. A dispatch for any other contract is `package.unknown_port`, as the
/// router answers a Port it does not have. Everything else passes through unchanged.
pub struct Provider {
    inner: Arc<dyn Backend>,
}

impl Provider {
    /// The wrapped Backend.
    #[must_use]
    pub fn wrap(inner: Arc<dyn Backend>) -> Arc<dyn Backend> {
        Arc::new(Self { inner })
    }
}

/// Points a Port dispatch at [`OWN_CONTRACT`] when it names this Package's contract.
fn bind(request: &mut BackendRequest) -> Result<(), BackendError> {
    if !PORT_OPERATIONS.contains(&request.operation.as_str()) {
        return Ok(());
    }
    let own = request.initialization.package().identity.clone();
    // A payload without a contract is left for the router to refuse as an invalid payload.
    let Some(contract) = request
        .payload
        .as_object_mut()
        .and_then(|payload| payload.get_mut("contract"))
    else {
        return Ok(());
    };
    if contract.as_str() == Some(own.as_str()) {
        *contract = JsonValue::String(OWN_CONTRACT.to_owned());
        Ok(())
    } else {
        Err(BackendError::new("package.unknown_port", false, json!({})))
    }
}

impl Backend for Provider {
    fn handle(
        &self,
        mut request: BackendRequest,
    ) -> Pin<Box<dyn Future<Output = Result<JsonValue, BackendError>> + Send + '_>> {
        match bind(&mut request) {
            Ok(()) => self.inner.handle(request),
            Err(error) => Box::pin(async move { Err(error) }),
        }
    }

    fn subscribe(
        &self,
        mut request: BackendRequest,
    ) -> Pin<Box<dyn Future<Output = Result<EventSubscription, BackendError>> + Send + '_>> {
        match bind(&mut request) {
            Ok(()) => self.inner.subscribe(request),
            Err(error) => Box::pin(async move { Err(error) }),
        }
    }
}
