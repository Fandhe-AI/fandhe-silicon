//! 名前を付けた group と、その中で device を指す rank の型（TASK-1801）。
//!
//! rank `r` は `new` に渡したスライスの添字 `r` の device を指す。
//! 集合通信の完了は [`CollectiveCompletion`] で見る。

use core::fmt;
use std::collections::HashMap;

use crate::capability::BackendKind;
use crate::device::Device;
use crate::error::ContractError;

mod completion;
mod matching;
mod request;

pub use completion::{
    __BackendCollectiveDependency, __BackendCollectiveOperation, __BackendCollectiveUses,
    CollectiveCompletion, CollectiveStatus,
};
pub use matching::{__BackendCollectiveMatch, __BackendCollectiveMatcher};
pub use request::{__BackendCollectiveBuffer, CollectiveRange, CollectiveRequest, ReduceOp};

/// rank で引ける、名前付きの device の借用の列。
///
/// 次の例のとおり、借用が残る device の `destroy` はコンパイルできない。
///
/// ```compile_fail,E0505
/// use fandhe_silicon_core::collective::CollectiveGroup;
/// use fandhe_silicon_core::device::Device;
///
/// fn f(device: Box<dyn Device>) {
///     let group = CollectiveGroup::new("workers", &[&*device]);
///     device.destroy();
///     drop(group);
/// }
/// ```
///
/// 先に `drop(group)` すれば `destroy` を呼べる。
///
/// ```
/// use fandhe_silicon_core::collective::CollectiveGroup;
/// use fandhe_silicon_core::device::Device;
///
/// fn f(device: Box<dyn Device>) {
///     let group = CollectiveGroup::new("workers", &[&*device]);
///     drop(group);
///     device.destroy();
/// }
/// ```
pub struct CollectiveGroup<'d> {
    name: String,
    devices: Vec<&'d dyn Device>,
    size: u32,
}

impl<'d> CollectiveGroup<'d> {
    /// `devices[r]` を rank `r` とする group を返す。`name` の一意性は求めない。
    ///
    /// # Errors
    ///
    /// - `InvalidArgument`: `name` か `devices` が空、`devices.len()` が `u32` を超える、
    ///   または同じ device が 2 回ある（`(backend(), generation())` が一致する 2 要素）。
    /// - `Unsupported`: `Vulkan`・`Dx12Compute`・`Gl` がある（並びで先の device の種類を返す）。
    /// - `DeviceLost`: 続けて読んだ `generation()` が違う。続く重複の `InvalidArgument` より先に返る。
    pub fn new(
        name: &str,
        devices: &[&'d dyn Device],
    ) -> Result<CollectiveGroup<'d>, ContractError> {
        if name.is_empty() {
            return Err(ContractError::InvalidArgument(
                "collective group name must not be empty".to_string(),
            ));
        }
        if devices.is_empty() {
            return Err(ContractError::InvalidArgument(format!(
                "collective group {name:?}: device list must not be empty"
            )));
        }
        let size = size_from_len(name, devices.len())?;

        let identities: Vec<(BackendKind, u64)> = devices
            .iter()
            .map(|d| (d.backend(), d.generation()))
            .collect();
        for &(backend, _) in &identities {
            match backend {
                BackendKind::Metal | BackendKind::Cuda => {}
                BackendKind::Vulkan | BackendKind::Dx12Compute | BackendKind::Gl => {
                    return Err(ContractError::Unsupported {
                        op: "collective_group",
                        backend,
                    });
                }
            }
        }
        for (device, &before) in devices.iter().zip(&identities) {
            let after = (device.backend(), device.generation());
            if after != before {
                return Err(ContractError::DeviceLost {
                    generation: after.1,
                });
            }
        }
        let mut positions = HashMap::with_capacity(identities.len());
        for (position, identity) in identities.into_iter().enumerate() {
            if let Some(first) = positions.insert(identity, position) {
                return Err(ContractError::InvalidArgument(format!(
                    "collective group {name:?}: devices at positions {first} and {position} are the same device"
                )));
            }
        }

        Ok(CollectiveGroup {
            name: name.to_string(),
            devices: devices.to_vec(),
            size,
        })
    }

    /// group の名前。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// group の device の数。
    pub fn size(&self) -> u32 {
        self.size
    }

    /// `rank` に当たる参加者を返す。呼び出しは group の状態を変えない。
    ///
    /// # Errors
    ///
    /// `rank >= size()` は `InvalidArgument`。
    pub fn participant(&self, rank: u32) -> Result<CollectiveParticipant<'_, 'd>, ContractError> {
        let device = usize::try_from(rank)
            .ok()
            .and_then(|index| self.devices.get(index))
            .copied()
            .ok_or_else(|| {
                ContractError::InvalidArgument(format!(
                    "collective group {:?}: rank {rank} is not less than group size {}",
                    self.name, self.size
                ))
            })?;
        Ok(CollectiveParticipant {
            group: self,
            device,
            rank,
        })
    }
}

/// `name` と `size` を書き、device の列は書かない。
impl fmt::Debug for CollectiveGroup<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CollectiveGroup")
            .field("name", &self.name)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// group の中の 1 つの rank。
pub struct CollectiveParticipant<'g, 'd> {
    group: &'g CollectiveGroup<'d>,
    device: &'d dyn Device,
    rank: u32,
}

impl<'d> CollectiveParticipant<'_, 'd> {
    /// group の中の番号（0 から）。
    pub fn rank(&self) -> u32 {
        self.rank
    }

    /// group の device の数。
    pub fn group_size(&self) -> u32 {
        self.group.size
    }

    /// この rank の device。背後実装だけが使う。
    #[doc(hidden)]
    pub fn __backend_device(&self) -> &'d dyn Device {
        self.device
    }
}

/// 並びの長さを group の大きさへ変換する。
fn size_from_len(name: &str, len: usize) -> Result<u32, ContractError> {
    u32::try_from(len).map_err(|_| {
        ContractError::InvalidArgument(format!(
            "collective group {name:?}: device count does not fit in u32"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_from_len_accepts_up_to_u32_max() {
        assert_eq!(size_from_len("g", 3), Ok(3));
        let max = usize::try_from(u32::MAX).expect("u32 fits in usize");
        assert_eq!(size_from_len("g", max), Ok(u32::MAX));
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn size_from_len_rejects_over_u32_max() {
        let over = usize::try_from(u64::from(u32::MAX) + 1).expect("64-bit usize");
        assert!(matches!(
            size_from_len("workers", over),
            Err(ContractError::InvalidArgument(message)) if message.contains("\"workers\"")
        ));
    }
}
