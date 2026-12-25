//! Metal の背後実装の描画の記録（`draw`・`draw_ex`）を、公開の口だけから確かめる（TASK-844 のポインタ）。
//!
//! `Profile::Graphics` の device の `graphics()` と `memory()` だけを呼び、深度なし・深度つきの記録、
//! 拒否の後の継続、模擬のロストの後の拒否、`submit_render` の返しを確かめる。
//! 記録の中身と受けない入力ごとの値は `backend_metal` の中の試験が持つ。
//! どの試験も Metal の device に触るので `#[ignore]` を付け、専用の device の回でだけ流す。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::{
    BindingLayout, ConstantBinding, PipelineHandle, PipelineInput,
};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::graphics::{
    CompareFunction, DepthConfig, DepthFormat, GraphicsOps, PixelFormat, RenderEncoder,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

/// 頂点の関数 3 つとフラグメントの関数 1 つ。`bare_vertex` は slot 0 の頂点の並びだけ、ほかは slot 0 が並び・slot 1 が倍率。
const SHADERS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    vertex float4 bare_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]]) {\n\
        return points[id];\n\
    }\n\
    vertex float4 first_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]],\n\
        constant float4& scale [[buffer(1)]]) {\n\
        return points[id] * scale;\n\
    }\n\
    vertex float4 second_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]],\n\
        constant float4& scale [[buffer(1)]]) {\n\
        return points[id] + scale;\n\
    }\n\
    fragment float4 flat_fragment() { return float4(1.0); }\n";

/// 頂点バッファの大きさ。頂点数 3 の呼び出しが収まる。
const VERTEX_BYTES: u64 = 16 * 8;

/// `Graphics` の device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request must succeed: {e:?}"),
    }
}

fn graphics(device: &dyn Device) -> &dyn GraphicsOps {
    device.graphics().expect("graphics ops")
}

fn msl(entry_point: &str) -> PipelineInput<'_> {
    PipelineInput::Msl {
        source: SHADERS,
        entry_point,
    }
}

fn layout() -> BindingLayout {
    BindingLayout::new(vec![0, 1])
}

/// 頂点バッファの slot 0 だけを使う配置。定数を渡さない呼び出しに合う。
fn bare_layout() -> BindingLayout {
    BindingLayout::new(vec![0])
}

/// `slots: [0]` の深度なしのパイプライン。
fn bare_pipeline(device: &dyn Device) -> PipelineHandle {
    graphics(device)
        .create_render_pipeline(msl("bare_vertex"), msl("flat_fragment"), &bare_layout())
        .expect("bare render pipeline")
}

/// `slots: [0]` の深度つきのパイプライン。
fn bare_depth_pipeline(device: &dyn Device) -> PipelineHandle {
    graphics(device)
        .create_render_pipeline_with_depth(
            msl("bare_vertex"),
            msl("flat_fragment"),
            &bare_layout(),
            DepthFormat::Depth32Float,
        )
        .expect("bare render pipeline with depth")
}

/// `slots: [0, 1]` の深度なしのパイプライン。
fn pipeline(device: &dyn Device, vertex: &str) -> PipelineHandle {
    graphics(device)
        .create_render_pipeline(msl(vertex), msl("flat_fragment"), &layout())
        .expect("render pipeline")
}

fn vertex_buffer(device: &dyn Device) -> BufferHandle {
    device
        .memory()
        .allocate(VERTEX_BYTES, BufferUsage::STORAGE)
        .expect("allocate")
}

/// 色だけの記録先を作り、拒否の値を持たないことを照らす。
fn color_encoder(device: &dyn Device) -> RenderEncoder {
    let ops = graphics(device);
    let target = ops
        .create_offscreen_target(512, 512, PixelFormat::Rgba8Unorm)
        .expect("target");
    let encoder = ops.create_render_encoder(&target);
    assert!(encoder.__backend_rejected().is_none());
    encoder
}

/// 深度つきの記録先を作り、拒否の値を持たないことを照らす。
fn depth_encoder(device: &dyn Device) -> RenderEncoder {
    let ops = graphics(device);
    let (color, depth) = ops
        .create_offscreen_target_with_depth(
            64,
            64,
            PixelFormat::Rgba8Unorm,
            DepthConfig {
                format: DepthFormat::Depth32Float,
                clear_value: 1.0,
                compare: CompareFunction::Less,
                write_enabled: true,
            },
        )
        .expect("targets");
    let encoder = ops.create_render_encoder_with_depth(&color, &depth, [0.0; 4]);
    assert!(encoder.__backend_rejected().is_none());
    encoder
}

/// `BufferHandle` は `Clone` を持たないので、同じ値で作り直した写しを返す。
fn forged_copy(h: &BufferHandle) -> BufferHandle {
    BufferHandle::__backend_new(
        h.__backend_generation(),
        h.__backend_id(),
        h.__backend_device_id(),
        h.size(),
        h.usage(),
    )
}

fn scale() -> [u8; 16] {
    [0; 16]
}

// REND-17
// REND-19
/// 深度なしの記録先に、2 つのパイプラインで `draw_ex`（定数 1 個）と `draw`（定数なし）が記録できる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn draw_ex_and_draw_record_on_a_color_recording() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let first = pipeline(device.as_ref(), "first_vertex");
    let second = bare_pipeline(device.as_ref());
    let buffer = vertex_buffer(device.as_ref());
    let mut encoder = color_encoder(device.as_ref());
    let bytes = scale();
    assert_eq!(
        ops.draw_ex(
            &mut encoder,
            &first,
            &buffer,
            3,
            &[ConstantBinding::new(1, &bytes)]
        ),
        Ok(())
    );
    assert_eq!(ops.draw(&mut encoder, &second, &buffer, 3), Ok(()));
}

// REND-17
/// 深度つきの描画先の組・パイプライン・記録先で `draw_ex` が記録できる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn draw_ex_records_on_a_depth_recording() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let pipeline = bare_depth_pipeline(device.as_ref());
    let buffer = vertex_buffer(device.as_ref());
    let mut encoder = depth_encoder(device.as_ref());
    assert_eq!(
        ops.draw_ex(&mut encoder, &pipeline, &buffer, 3, &[]),
        Ok(())
    );
}

// REND-17
// REND-19
/// 別の device の入力・解放したバッファ・slot 0 の定数が拒まれ、拒否の後も同じ記録先に記録できる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn rejected_inputs_leave_the_recording_usable() {
    let device = new_device();
    let other = new_device();
    let ops = graphics(device.as_ref());
    let own_pipeline = bare_pipeline(device.as_ref());
    let own_scaled_pipeline = pipeline(device.as_ref(), "first_vertex");
    let own_buffer = vertex_buffer(device.as_ref());
    let mut encoder = color_encoder(device.as_ref());
    let foreign_pipeline = pipeline(other.as_ref(), "first_vertex");
    let foreign_buffer = vertex_buffer(other.as_ref());
    let mut foreign_encoder = color_encoder(other.as_ref());
    let bytes = scale();

    assert_eq!(
        ops.draw_ex(&mut foreign_encoder, &own_pipeline, &own_buffer, 3, &[]),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(
        ops.draw_ex(&mut encoder, &foreign_pipeline, &own_buffer, 3, &[]),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(
        ops.draw_ex(&mut encoder, &own_pipeline, &foreign_buffer, 3, &[]),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(
        ops.draw_ex(&mut encoder, &own_pipeline, &own_buffer, 3, &[]),
        Ok(())
    );

    let stale = forged_copy(&own_buffer);
    device.memory().free(own_buffer);
    match ops.draw_ex(&mut encoder, &own_pipeline, &stale, 3, &[]) {
        Err(ContractError::InvalidArgument(message)) => {
            assert!(message.starts_with("draw_ex: "), "{message}");
        }
        other => panic!("expected InvalidArgument, got {other:?}"),
    }

    let live = vertex_buffer(device.as_ref());
    match ops.draw_ex(
        &mut encoder,
        &own_pipeline,
        &live,
        3,
        &[ConstantBinding::new(0, &bytes)],
    ) {
        Err(ContractError::InvalidArgument(message)) => {
            assert!(message.starts_with("draw_ex: "), "{message}");
        }
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
    assert_eq!(
        ops.draw_ex(
            &mut encoder,
            &own_scaled_pipeline,
            &live,
            3,
            &[ConstantBinding::new(1, &bytes)]
        ),
        Ok(())
    );
    assert_eq!(ops.draw(&mut encoder, &own_pipeline, &live, 3), Ok(()));
}

// REND-17
/// 模擬のロストの後の `draw_ex` は、その時点の世代の `DeviceLost` を返す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn draw_ex_after_a_simulated_loss_is_device_lost() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let pipeline = bare_pipeline(device.as_ref());
    let buffer = vertex_buffer(device.as_ref());
    let mut encoder = color_encoder(device.as_ref());
    let before = device.generation();
    if let Err(e) = inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    ) {
        panic!("loss must be injected: {e:?}");
    }
    let generation = device.generation();
    assert_ne!(generation, before);
    assert_eq!(
        ops.draw_ex(&mut encoder, &pipeline, &buffer, 3, &[]),
        Err(ContractError::DeviceLost { generation })
    );
}

// REND-17
/// 描画を記録した記録先でも `submit_render` は `Unsupported` を返し、投入しない記録先を持ったまま device を落としてもよい。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn submit_render_returns_unsupported_after_draws() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let pipeline = bare_pipeline(device.as_ref());
    let buffer = vertex_buffer(device.as_ref());
    let mut encoder = color_encoder(device.as_ref());
    assert_eq!(ops.draw(&mut encoder, &pipeline, &buffer, 3), Ok(()));
    assert_eq!(
        ops.submit_render(encoder, &[]).err(),
        Some(ContractError::Unsupported {
            op: "submit_render",
            backend: BackendKind::Metal,
        })
    );
    let held = color_encoder(device.as_ref());
    drop(device);
    drop(held);
}

/// 記録先を `submit_render` に渡すことと捨てることを 100 回ずつくり返しても、次の作成が戻る。
///
/// 戻らないときに止まったままにならないよう、別のスレッドで流し、時間の上限で失敗にする。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn refused_and_discarded_recordings_leave_room_for_new_ones() {
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let device = new_device();
        let ops = graphics(device.as_ref());
        let target = ops
            .create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm)
            .expect("target");
        for _ in 0..100 {
            let refused = ops.submit_render(ops.create_render_encoder(&target), &[]);
            assert!(matches!(refused, Err(ContractError::Unsupported { .. })));
            let discarded = ops.create_render_encoder(&target);
            assert!(discarded.__backend_rejected().is_none(), "{discarded:?}");
        }
        done.send(()).expect("send");
    });
    finished
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("creation must return after many refused or discarded recordings");
}

/// 32 個の記録先を開いたまま作った 33 個目は、`draw`・`draw_ex` が `CapacityExceeded` を返す。計算の投入は戻り、記録先を 1 つ
/// `submit_render` に渡すと、また作れる。別のスレッドで流し、時間の上限で失敗にする。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_recording_over_the_open_limit_refuses_draws_and_leaves_the_device_usable() {
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let device = new_device();
        let ops = graphics(device.as_ref());
        let pipeline = bare_pipeline(device.as_ref());
        let buffer = vertex_buffer(device.as_ref());
        let target = ops
            .create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut open: Vec<RenderEncoder> = (0..32)
            .map(|_| ops.create_render_encoder(&target))
            .collect();
        let mut refused = ops.create_render_encoder(&target);
        let full = Err(ContractError::CapacityExceeded {
            op: "create_render_encoder",
            backend: BackendKind::Metal,
            capacity: 32,
        });
        assert_eq!(ops.draw(&mut refused, &pipeline, &buffer, 3), full);
        assert_eq!(ops.draw_ex(&mut refused, &pipeline, &buffer, 3, &[]), full);
        for encoder in &mut open {
            assert_eq!(ops.draw(encoder, &pipeline, &buffer, 3), Ok(()));
        }
        let queue = device.queue();
        queue.submit(queue.create_encoder(), &[]).expect("submit");
        let closed = open.pop().expect("an open recording");
        assert!(ops.submit_render(closed, &[]).is_err());
        let mut again = ops.create_render_encoder(&target);
        assert_eq!(ops.draw(&mut again, &pipeline, &buffer, 3), Ok(()));
        done.send(()).expect("send");
    });
    finished
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("every call must return while the limit is reached");
}

/// 指定の `slots` の深度なしのパイプライン。
fn pipeline_with_slots(device: &dyn Device, vertex: &str, slots: Vec<u32>) -> PipelineHandle {
    graphics(device)
        .create_render_pipeline(
            msl(vertex),
            msl("flat_fragment"),
            &BindingLayout::new(slots),
        )
        .expect("render pipeline with slots")
}

/// `InvalidArgument` で、文が `prefix` で始まり `cause` を含むことを照らす。
fn assert_rejected(result: Result<(), ContractError>, prefix: &str, cause: &str) {
    match result {
        Err(ContractError::InvalidArgument(message)) => {
            assert!(message.starts_with(prefix), "{message}");
            assert!(message.contains(cause), "{message}");
        }
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

// BIND-10
/// `slots` に無い定数の slot・使われない `slots` の slot が拒まれ、拒否の後も同じ記録先に記録できる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn draw_rejects_slots_that_do_not_match_the_layout() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let bare = bare_pipeline(device.as_ref());
    let both = pipeline(device.as_ref(), "first_vertex");
    let buffer = vertex_buffer(device.as_ref());
    let mut encoder = color_encoder(device.as_ref());
    let bytes = scale();

    assert_rejected(
        ops.draw_ex(
            &mut encoder,
            &bare,
            &buffer,
            3,
            &[ConstantBinding::new(1, &bytes)],
        ),
        "draw_ex: ",
        "slot 1 is not in the binding layout",
    );
    let no_vertex_slot = pipeline_with_slots(device.as_ref(), "bare_vertex", vec![1]);
    assert_rejected(
        ops.draw_ex(
            &mut encoder,
            &no_vertex_slot,
            &buffer,
            3,
            &[ConstantBinding::new(1, &bytes)],
        ),
        "draw_ex: ",
        "slot 0 is not in the binding layout",
    );
    assert_rejected(
        ops.draw(&mut encoder, &both, &buffer, 3),
        "draw: ",
        "not used by the draw",
    );
    assert_rejected(
        ops.draw_ex(&mut encoder, &both, &buffer, 3, &[]),
        "draw_ex: ",
        "not used by the draw",
    );
    assert_eq!(ops.draw(&mut encoder, &bare, &buffer, 3), Ok(()));
    assert_eq!(
        ops.draw_ex(
            &mut encoder,
            &both,
            &buffer,
            3,
            &[ConstantBinding::new(1, &bytes)]
        ),
        Ok(())
    );
}

// BIND-31
/// 定数の合計がちょうど 4096 バイトなら記録され、4097 バイトは拒まれる。拒否の後も記録できる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn draw_ex_accepts_a_constant_total_of_exactly_the_limit_and_rejects_one_more() {
    let device = new_device();
    let ops = graphics(device.as_ref());
    let pipeline = pipeline_with_slots(device.as_ref(), "first_vertex", vec![0, 1, 2]);
    let buffer = vertex_buffer(device.as_ref());
    let mut encoder = color_encoder(device.as_ref());
    let a = vec![2_u8; 2048];
    let b = vec![3_u8; 2048];
    let c = vec![4_u8; 2049];
    let exact = [ConstantBinding::new(1, &a), ConstantBinding::new(2, &b)];

    assert_eq!(
        ops.draw_ex(&mut encoder, &pipeline, &buffer, 3, &exact),
        Ok(())
    );
    assert_rejected(
        ops.draw_ex(
            &mut encoder,
            &pipeline,
            &buffer,
            3,
            &[ConstantBinding::new(1, &a), ConstantBinding::new(2, &c)],
        ),
        "draw_ex: ",
        "constants total",
    );
    assert_eq!(
        ops.draw_ex(&mut encoder, &pipeline, &buffer, 3, &exact),
        Ok(())
    );
}
