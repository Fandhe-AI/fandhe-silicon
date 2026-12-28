//! バッファの対応付けの 4 つの操作が、device を包む 2 つの型を通って中の device へ届くことの公開テスト（TASK-2959 のポインタのみ）。
//!
//! 引数が変わらずに中へ届くこと、ビューの中身とコールバックの値が変わらずに返ることを確かめる。実際の device は開かない。

mod scoped_device;

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MapMode};
use fandhe_silicon_core::scoped_device::__backend_scoped;
#[cfg(feature = "api-validation")]
use fandhe_silicon_core::validation_layer::ValidationLayer;

use scoped_device::Counted;

type Wrap = fn(Box<dyn Device>) -> Box<dyn Device>;

/// 包み方の名前と、包む関数。
const WRAPS: &[(&str, Wrap)] = &[
    ("scoped", __backend_scoped),
    #[cfg(feature = "api-validation")]
    ("validation", |d| Box::new(ValidationLayer::new(d))),
];

/// `map_async` を呼び、コールバックが受けた値を並べて返す。
fn map(
    device: &dyn Device,
    buffer: &BufferHandle,
    mode: MapMode,
    offset: u64,
    len: u64,
) -> Vec<Result<(), ContractError>> {
    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&got);
    let callback = Box::new(move |r| sink.lock().unwrap().push(r));
    device
        .memory()
        .map_async(buffer, mode, offset, len, callback);
    std::mem::take(&mut *got.lock().unwrap())
}

#[test]
fn arguments_and_values_pass_through_the_wrappers() {
    for (name, wrap) in WRAPS {
        let (inner, ops, _) = Counted::new(None);
        let args = std::rc::Rc::clone(&inner.args);
        let device = wrap(Box::new(inner));
        let mut buffer = BufferHandle::__backend_new(1, 21, 1, 64, BufferUsage::MAP_READ);

        assert_eq!(map(&*device, &buffer, MapMode::Read, 8, 16), [Ok(())]);
        assert_eq!(map(&*device, &buffer, MapMode::Write, 24, 4), [Ok(())]);
        let read = device.memory().mapped_range(&buffer, 32, 12).unwrap();
        assert_eq!(&read[..], [5, 6, 7], "{name}");
        drop(read);
        let write = device.memory().mapped_range_mut(&mut buffer, 40, 20);
        assert_eq!(write.map(|v| v.len()), Ok(0), "{name}");
        assert_eq!(device.memory().unmap(&mut buffer), Ok(()));

        let expected: [&[u64]; 5] = [
            &[21, 0, 8, 16],
            &[21, 1, 24, 4],
            &[21, 32, 12],
            &[21, 40, 20],
            &[21],
        ];
        assert_eq!(*args.borrow(), expected.concat(), "{name}");
        assert_eq!(
            *ops.borrow(),
            [
                "map_async",
                "map_async",
                "mapped_range",
                "mapped_range_mut",
                "unmap"
            ],
            "{name}"
        );
    }
}

#[test]
fn a_failure_passes_through_the_wrappers_unchanged() {
    let error = ContractError::AllocationFailed { requested_bytes: 8 };
    for (name, wrap) in WRAPS {
        let (inner, _, _) = Counted::new(Some(error.clone()));
        let device = wrap(Box::new(inner));
        let memory = device.memory();
        let mut buffer = BufferHandle::__backend_new(1, 21, 1, 64, BufferUsage::MAP_READ);
        let mapped = map(&*device, &buffer, MapMode::Read, 0, 8);
        assert_eq!(mapped, [Err(error.clone())], "{name}");
        let read = memory.mapped_range(&buffer, 0, 8).map(drop);
        assert_eq!(read, Err(error.clone()), "{name}");
        let write = memory.mapped_range_mut(&mut buffer, 0, 8).map(drop);
        assert_eq!(write, Err(error.clone()), "{name}");
        assert_eq!(memory.unmap(&mut buffer), Err(error.clone()), "{name}");
    }
}
