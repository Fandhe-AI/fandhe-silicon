//! 外部メモリと完了の合図を渡して描く 4 段を、試験用の device と呼び出しを記録する
//! `ExternalInterop` の実装で流す試験（TASK-991 の 1/4）。
//!
//! 確かめるのは呼び出しの順と値の受け渡しで、描画の結果ではない。機材には触れない。

#[path = "interop_cuda_to_vulkan_flow/flow.rs"]
mod flow;

use std::cell::RefCell;
use std::rc::Rc;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::{ImportedSemaphoreHandle, SubmitToken};
use fandhe_silicon_core::interop::{
    ExternalInterop, ExternalMemoryHandle, ExternalSemaphoreHandle,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::stub_device::StubDeviceProvider;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Exporter,
    Importer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    ExportMemory {
        side: Side,
        buffer_size: u64,
        buffer_usage: BufferUsage,
        returned: u64,
    },
    ImportMemory {
        side: Side,
        external: u64,
        byte_len: u64,
        usage: BufferUsage,
    },
    ExportSemaphore {
        side: Side,
        token: SubmitToken,
        returned: u64,
    },
    ImportSemaphore {
        side: Side,
        external: u64,
        returned: u64,
    },
}

impl Call {
    fn name(&self) -> &'static str {
        match self {
            Call::ExportMemory { .. } => "export_memory",
            Call::ImportMemory { .. } => "import_memory",
            Call::ExportSemaphore { .. } => "export_semaphore",
            Call::ImportSemaphore { .. } => "import_semaphore",
        }
    }

    fn side(&self) -> Side {
        match self {
            Call::ExportMemory { side, .. }
            | Call::ImportMemory { side, .. }
            | Call::ExportSemaphore { side, .. }
            | Call::ImportSemaphore { side, .. } => *side,
        }
    }
}

type Log = Rc<RefCell<Vec<Call>>>;

/// 受けた値を共有のログへ積む。`fail_on` に当たる操作は積んだ後に `Err` を返す。
struct RecordingInterop {
    side: Side,
    log: Log,
    base_id: u64,
    fail_on: Option<&'static str>,
}

impl RecordingInterop {
    fn new(side: Side, log: &Log, base_id: u64, fail_on: Option<&'static str>) -> Self {
        Self {
            side,
            log: Rc::clone(log),
            base_id,
            fail_on,
        }
    }

    fn check(&self, name: &'static str) -> Result<(), ContractError> {
        if self.fail_on == Some(name) {
            return Err(ContractError::InvalidArgument(format!(
                "{name} rejected by the test"
            )));
        }
        Ok(())
    }
}

impl ExternalInterop for RecordingInterop {
    fn export_memory(&self, buffer: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
        self.log.borrow_mut().push(Call::ExportMemory {
            side: self.side,
            buffer_size: buffer.size(),
            buffer_usage: buffer.usage(),
            returned: self.base_id,
        });
        self.check("export_memory")?;
        Ok(ExternalMemoryHandle::__backend_new(
            self.base_id,
            false,
            None,
        ))
    }

    fn import_memory(
        &self,
        external: ExternalMemoryHandle,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.log.borrow_mut().push(Call::ImportMemory {
            side: self.side,
            external: external.__backend_id(),
            byte_len,
            usage,
        });
        self.check("import_memory")?;
        Ok(BufferHandle::__backend_new(
            0,
            self.base_id,
            0,
            byte_len,
            usage,
        ))
    }

    fn export_semaphore(
        &self,
        token: SubmitToken,
    ) -> Result<ExternalSemaphoreHandle, ContractError> {
        self.log.borrow_mut().push(Call::ExportSemaphore {
            side: self.side,
            token,
            returned: self.base_id + 1,
        });
        self.check("export_semaphore")?;
        Ok(ExternalSemaphoreHandle::__backend_new(
            self.base_id + 1,
            false,
        ))
    }

    fn import_semaphore(
        &self,
        external: ExternalSemaphoreHandle,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        self.log.borrow_mut().push(Call::ImportSemaphore {
            side: self.side,
            external: external.__backend_id(),
            returned: self.base_id + 1,
        });
        self.check("import_semaphore")?;
        Ok(ImportedSemaphoreHandle::__backend_new(self.base_id + 1))
    }
}

fn device(backend: BackendKind, profile: Profile) -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("device")
}

fn devices() -> (Box<dyn Device>, Box<dyn Device>) {
    (
        device(BackendKind::Cuda, Profile::ComputeOnly),
        device(BackendKind::Vulkan, Profile::Graphics),
    )
}

fn names(log: &Log) -> Vec<&'static str> {
    log.borrow().iter().map(Call::name).collect()
}

fn pair(
    log: &Log,
    exporter_fail: Option<&'static str>,
    importer_fail: Option<&'static str>,
) -> (RecordingInterop, RecordingInterop) {
    (
        RecordingInterop::new(Side::Exporter, log, 100, exporter_fail),
        RecordingInterop::new(Side::Importer, log, 200, importer_fail),
    )
}

/// 描画側の投入がここまで 1 度も呼ばれていないこと（次の通し番号が 1）を確かめる。
fn assert_consumer_never_submitted(c: &dyn Device) {
    let buf = BufferHandle::__backend_new(0, 1, c.generation(), 48, BufferUsage::VERTEX);
    let probe = flow::draw_with(c, &buf, &[]).expect("probe");
    assert_eq!(probe.submit.expect("submit").sequence, 1);
}

// 4 つの操作が 1 回ずつ、書き出し側と取り込み側を交互に、この順で呼ばれる。
#[test]
fn the_four_stages_call_the_contract_operations_in_order() {
    let (p, c) = devices();
    let log: Log = Rc::default();
    let (ex, im) = pair(&log, None, None);
    flow::share_and_draw_frame(&*p, &*c, &ex, &im).expect("flow");
    assert_eq!(
        names(&log),
        [
            "export_memory",
            "import_memory",
            "export_semaphore",
            "import_semaphore"
        ]
    );
    let sides: Vec<Side> = log.borrow().iter().map(Call::side).collect();
    assert_eq!(
        sides,
        [
            Side::Exporter,
            Side::Importer,
            Side::Exporter,
            Side::Importer
        ]
    );
}

// 書き出した値がそのまま取り込みへ渡り、取り込んだ buffer は元の大きさと取り込みの用途を持つ。
#[test]
fn the_imported_values_are_the_exported_values() {
    let (p, c) = devices();
    let log: Log = Rc::default();
    let (ex, im) = pair(&log, None, None);
    let out = flow::share_and_draw_frame(&*p, &*c, &ex, &im).expect("flow");
    let calls = log.borrow().clone();
    assert_eq!(
        calls[0],
        Call::ExportMemory {
            side: Side::Exporter,
            buffer_size: 48,
            buffer_usage: BufferUsage::STORAGE | BufferUsage::EXPORTABLE,
            returned: 100,
        }
    );
    assert_eq!(
        calls[1],
        Call::ImportMemory {
            side: Side::Importer,
            external: 100,
            byte_len: 48,
            usage: BufferUsage::VERTEX,
        }
    );
    assert_eq!(
        calls[2],
        Call::ExportSemaphore {
            side: Side::Exporter,
            token: out.compute_token,
            returned: 101,
        }
    );
    assert_eq!(
        calls[3],
        Call::ImportSemaphore {
            side: Side::Importer,
            external: 101,
            returned: 201,
        }
    );
    assert_eq!(out.compute_token.sequence, 1);
    assert_eq!(out.compute_token.generation, p.generation());
    assert_eq!(out.vertices.size(), 48);
    assert_eq!(out.imported.size(), 48);
    assert_eq!(out.imported.usage(), BufferUsage::VERTEX);
}

// 取り込んだ合図は描画の投入の待ちとして届く。試験用の device は待ちつきの投入を拒み、空の待ちなら通す。
#[test]
fn the_imported_semaphore_reaches_submit_render_as_a_wait() {
    let (p, c) = devices();
    let log: Log = Rc::default();
    let (ex, im) = pair(&log, None, None);
    let out = flow::share_and_draw_frame(&*p, &*c, &ex, &im).expect("flow");
    assert!(matches!(
        out.draw.draw,
        Err(ContractError::Unsupported { op: "draw", .. })
    ));
    assert!(matches!(
        out.draw.submit,
        Err(ContractError::Unsupported {
            op: "submit_render(wait)",
            ..
        })
    ));
    let again = flow::draw_with(&*c, &out.imported, &[]).expect("draw_with");
    let token = again.submit.expect("submit without wait");
    assert_eq!(c.queue().poll(token), CompletionState::Complete);
}

// 取り込みが失敗したら、合図の段も描画の投入も呼ばれない。
#[test]
fn an_import_failure_stops_before_the_semaphore_stage() {
    let (p, c) = devices();
    let log: Log = Rc::default();
    let (ex, im) = pair(&log, None, Some("import_memory"));
    let r = flow::share_and_draw_frame(&*p, &*c, &ex, &im);
    assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
    assert_eq!(names(&log), ["export_memory", "import_memory"]);
    assert_consumer_never_submitted(&*c);
}

// 合図の書き出しが失敗したら、合図の取り込みも描画の投入も呼ばれない。
#[test]
fn a_semaphore_export_failure_does_not_import_or_submit() {
    let (p, c) = devices();
    let log: Log = Rc::default();
    let (ex, im) = pair(&log, Some("export_semaphore"), None);
    let r = flow::share_and_draw_frame(&*p, &*c, &ex, &im);
    assert!(r.is_err());
    assert_eq!(
        names(&log),
        ["export_memory", "import_memory", "export_semaphore"]
    );
    assert_consumer_never_submitted(&*c);
}
