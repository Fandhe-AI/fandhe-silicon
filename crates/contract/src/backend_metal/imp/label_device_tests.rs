//! 記録先の名前がコマンドバッファに付くことと、捕捉の操作の値を Metal の device で照らす試験（TASK-1918 のポインタ）。どの試験も ignore 属性付き。

use super::super::{CUSTOM_PORT_AVAILABLE, LABEL_DELIVERY};
use super::*;

fn new_device(discard_labels: bool) -> MetalDevice {
    let device = MTLCreateSystemDefaultDevice().expect("default device");
    let queue = device.newCommandQueue().expect("queue");
    let mut created = MetalDevice::new(
        __backend_next_device_id().expect("id"),
        take_next(&NEXT_GENERATION).expect("generation"),
        String::new(),
        LimitsTable {
            max_buffer_bytes: 1 << 20,
            max_dispatch_dims: [u32::MAX; 3],
            max_texture_size: MAX_TEXTURE_SIZE,
        },
        device,
        queue,
    );
    created.discard_labels = discard_labels;
    created
}

/// 名前を順に付けた記録先を 1 つずつ作り、まとめて投入したコマンドバッファの名前を返す。
fn submitted_label(device: &MetalDevice, encoders: &[&[&str]]) -> Option<String> {
    let commands = encoders
        .iter()
        .map(|labels| {
            let mut encoder = device.create_encoder();
            for label in *labels {
                assert_eq!(device.set_encoder_label(&mut encoder, label), Ok(()));
            }
            encoder
        })
        .collect();
    device.hold_commits();
    device.submit_many(commands, &[], &[]).expect("submit_many");
    let held = device.release_held_commits();
    assert_eq!(held.len(), 1);
    held[0].label().map(|label| label.to_string())
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_command_buffer_carries_the_encoder_label() {
    let device = new_device(false);
    assert_eq!(submitted_label(&device, &[&[]]), None);
    assert_eq!(
        submitted_label(&device, &[&["first", "名前"]]).as_deref(),
        Some("名前")
    );
    assert_eq!(
        submitted_label(&device, &[&[], &["b"], &["c"]]).as_deref(),
        Some("b")
    );
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_command_buffer_carries_the_label_with_residency_sets() {
    let device = new_device(false);
    let set = device
        .create_residency_set()
        .expect("this test needs macOS 15 and Apple6");
    device.residency_set_commit(&set).expect("commit");
    let commands = [None, Some("b"), Some("c")]
        .map(|label| {
            let mut encoder = device.create_encoder();
            if let Some(label) = label {
                assert_eq!(device.set_encoder_label(&mut encoder, label), Ok(()));
            }
            encoder
        })
        .into();
    device.hold_commits();
    device
        .submit_with_residency_sets(commands, &[], &[], &[&set])
        .expect("submit_with_residency_sets");
    let held = device.release_held_commits();
    assert_eq!(held.len(), 1);
    assert_eq!(
        held[0].label().map(|label| label.to_string()).as_deref(),
        Some("b")
    );
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_device_that_discards_labels_accepts_them_and_sets_none() {
    let device = new_device(true);
    assert_eq!(submitted_label(&device, &[&["a"]]), None);
    assert_eq!(device.query_ex(LABEL_DELIVERY), CUSTOM_PORT_AVAILABLE);
    let mut encoder = device.create_encoder();
    assert!(matches!(
        device.set_encoder_label(&mut encoder, "a\0b"),
        Err(ContractError::InvalidArgument(_))
    ));
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn an_encoder_of_another_device_is_a_device_mismatch() {
    let (device, other) = (new_device(false), new_device(false));
    let mut encoder = other.create_encoder();
    assert_eq!(
        device.set_encoder_label(&mut encoder, "a"),
        Err(ContractError::DeviceMismatch)
    );
}

/// 名前の有無で、コピーとクリアの結果は変わらない。
#[cfg(feature = "native-blocking-wait")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn labels_do_not_change_the_result() {
    let usage = BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let input: Vec<u8> = (0..64).collect();
    let outputs = [None, Some("copy"), Some("")].map(|label| {
        let device = new_device(false);
        let src = device.allocate(64, usage).expect("allocate");
        let dst = device.allocate(64, usage).expect("allocate");
        device.upload(&src, 0, &input).expect("upload");
        let mut encoder = device.create_encoder();
        if let Some(label) = label {
            assert_eq!(device.set_encoder_label(&mut encoder, label), Ok(()));
        }
        device
            .copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, 64)
            .expect("copy");
        device
            .clear_buffer(&mut encoder, &dst, 0, 16)
            .expect("clear");
        let token = device.submit(encoder, &[]).expect("submit");
        device.wait_blocking(token, None).expect("wait");
        device.download_blocking(&dst, 0, 64).expect("read")
    });
    let want: Vec<u8> = (0..64).map(|i| if i < 16 { 0 } else { i }).collect();
    assert_eq!(outputs, [want.clone(), want.clone(), want]);
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn both_captures_are_unsupported() {
    let device = new_device(false);
    for destination in [
        CaptureDestination::DeveloperTools,
        CaptureDestination::TraceDocument("".into()),
    ] {
        assert_eq!(
            device.begin_capture(&destination).map(drop),
            Err(super::super::capture_unsupported("begin_capture"))
        );
        assert_eq!(
            device.start_capture(&destination).map(drop),
            Err(super::super::capture_unsupported("start_capture"))
        );
    }
}
