//! Who this Package is, as the Host says at run time.
//!
//! The Package identity is never written in this source. The Host sends it in the `initialize`
//! frame, and the SDK exposes it as `Initialization::package().identity`. A copy of this Package
//! re-identified under another identity therefore runs unchanged.

use cloudless_package_sdk::PackageInfo;

/// The identities this process runs under, taken from the Host's initialization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeIdentity {
    package: String,
    contract: String,
}

impl RuntimeIdentity {
    /// The identities for the Package the Host admitted.
    ///
    /// The Port Contract identity equals the Package identity, so a re-identified copy publishes
    /// its own contract rather than this one.
    #[must_use]
    pub fn from_package(package: &PackageInfo) -> Self {
        Self {
            package: package.identity.clone(),
            contract: package.identity.clone(),
        }
    }

    /// The Package identity the Host admitted.
    #[must_use]
    pub fn package(&self) -> &str {
        &self.package
    }

    /// The identity of the Port Contract this Package provides.
    #[must_use]
    pub fn contract(&self) -> &str {
        &self.contract
    }
}
