//! 背後実装を束ねる instance `BundledInstance` の作成を持つ（TASK-2967）。
//!
//! 記述子の集合とビルドが持つ集合の積だけを作り、別の背後実装へは倒さない。

#![forbid(unsafe_code)]

mod part;
#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::Arc;

use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::{BackendError, InstanceDescriptor};

use crate::build_backends::enabled_backends;
use part::{BackendPart, PartCtor};

/// 部品の無い背後実装の失敗の理由。
const NOT_PROVIDED: &str = "adapter enumeration is not provided";

/// 背後実装ごとの部品を 1 つに束ねた instance。
pub struct BundledInstance {
    shared: Arc<Shared>,
}

/// `BundledInstance` の中身。束ねた集合は `parts` の種類の列が表す。
struct Shared {
    parts: Vec<(BackendKind, Arc<dyn BackendPart>)>,
    errors: Vec<BackendError>,
}

impl BundledInstance {
    /// `descriptor` の集合とビルドが持つ集合の積から instance を作る。
    ///
    /// どの背後実装の部品も渡さないので、積が空でなければ `DeviceUnavailable` を返す。
    ///
    /// # Errors
    ///
    /// - 積が空: `ContractError::InvalidCombination`
    /// - 部品を 1 つも作れない: `ContractError::DeviceUnavailable`
    ///
    /// ```
    /// use fandhe_silicon_contract::instance::BundledInstance;
    /// use fandhe_silicon_core::backend_set::BackendSet;
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::instance::InstanceDescriptor;
    ///
    /// let mut descriptor = InstanceDescriptor::default();
    /// descriptor.backends = BackendSet::DX12_COMPUTE;
    /// let result = BundledInstance::new(&descriptor);
    /// assert!(matches!(result, Err(ContractError::InvalidCombination(_))));
    /// ```
    pub fn new(descriptor: &InstanceDescriptor) -> Result<Self, ContractError> {
        Self::from_parts(descriptor, enabled_backends(), &[])
    }

    /// `new` の本体。ビルドの集合 `enabled` と部品を作る関数 `parts` を引数で受ける。
    ///
    /// 一部だけ作れないときは `Ok` で、失敗は `errors` に作る順で残る。
    pub(crate) fn from_parts(
        descriptor: &InstanceDescriptor,
        enabled: BackendSet,
        parts: &[(BackendKind, &PartCtor)],
    ) -> Result<Self, ContractError> {
        let kinds: Vec<BackendKind> = descriptor
            .backends
            .intersection(enabled)
            .iter()
            .filter_map(BackendSet::to_kind)
            .collect();
        if kinds.is_empty() {
            let requested: Vec<BackendKind> = descriptor
                .backends
                .iter()
                .filter_map(BackendSet::to_kind)
                .collect();
            return Err(ContractError::InvalidCombination(format!(
                "none of the requested backends {requested:?} is included in this build"
            )));
        }

        let mut created = Vec::new();
        let mut failures = Vec::new();
        for kind in kinds {
            let result = match parts.iter().find(|(k, _)| *k == kind) {
                Some((_, ctor)) => ctor(descriptor),
                None => Err(NOT_PROVIDED.to_owned()),
            };
            match result {
                Ok(part) => created.push((kind, part)),
                Err(reason) => failures.push((kind, reason)),
            }
        }

        if created.is_empty() {
            let detail: Vec<String> = failures
                .iter()
                .map(|(kind, reason)| format!("{kind:?}: {reason}"))
                .collect();
            return Err(ContractError::DeviceUnavailable(format!(
                "no backend could be created ({})",
                detail.join("; ")
            )));
        }

        let errors = failures
            .into_iter()
            .map(|(kind, reason)| BackendError::new(kind, ContractError::DeviceUnavailable(reason)))
            .collect();
        Ok(Self {
            shared: Arc::new(Shared {
                parts: created,
                errors,
            }),
        })
    }
}

impl fmt::Debug for BundledInstance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let backends: Vec<BackendKind> = self.shared.parts.iter().map(|(kind, _)| *kind).collect();
        f.debug_struct("BundledInstance")
            .field("backends", &backends)
            .field("errors", &self.shared.errors)
            .finish()
    }
}
