//! 早い深度の試験・重心座標・頂点ごとの値の 3 機能を Metal の device で照らす試験（TASK-1166 のポインタ）。
//! どの試験も ignore 属性付き。

use super::*;
use fandhe_silicon_core::capability::CapabilityEvidence;
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::{
    FEATURE_SHADER_BARYCENTRICS, FEATURE_SHADER_EARLY_DEPTH_TEST, FEATURE_SHADER_PER_VERTEX,
};
use fandhe_silicon_core::graphics::{
    CompareFunction, DepthConfig, DepthFormat, GraphicsOps, PixelFormat, ScissorRect,
};
use fandhe_silicon_core::parity::pixel::{PixelView, T3, compare_pixels, compare_pixels_exact};
use std::time::Duration;

/// 投入の完了を待つ上限。
const WAIT_LIMIT: Duration = Duration::from_secs(5);

/// 描画先の幅と高さ。縦横の取り違えが分かるように正方形にしない。
const WIDTH: u32 = 64;
const HEIGHT: u32 = 32;

/// 画面全体を覆う 1 つの三角形。
const COVERING: [[f32; 4]; 3] = [
    [-1.0, -1.0, 0.0, 1.0],
    [3.0, -1.0, 0.0, 1.0],
    [-1.0, 3.0, 0.0, 1.0],
];

/// 頂点関数と、重心座標を色に出すフラグメント関数。
const BARYCENTRIC_SHADERS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    vertex float4 bare_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]]) {\n\
        return points[id];\n\
    }\n\
    fragment float4 barycentric_fragment(float3 b [[barycentric_coord]]) {\n\
        return float4(b, 1.0);\n\
    }\n";

/// 頂点関数と、早い深度の試験の指定か深度の出力の、片方だけを持つフラグメント関数。
const SINGLE_SHADERS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    vertex float4 bare_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]]) {\n\
        return points[id];\n\
    }\n\
    [[early_fragment_tests]] fragment float4 early_fragment() { return float4(1.0); }\n\
    struct DepthOut { float4 color [[color(0)]]; float depth [[depth(any)]]; };\n\
    fragment DepthOut depth_output_fragment() {\n\
        DepthOut out;\n\
        out.color = float4(1.0);\n\
        out.depth = 0.5;\n\
        return out;\n\
    }\n";

/// 2 つを併せ持つフラグメント関数。コンパイルの失敗が対照を巻き込まないようにソースを分ける。
const COMBINED_SHADER: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    struct DepthOut { float4 color [[color(0)]]; float depth [[depth(any)]]; };\n\
    [[early_fragment_tests]] fragment DepthOut early_depth_fragment() {\n\
        DepthOut out;\n\
        out.color = float4(1.0);\n\
        out.depth = 0.5;\n\
        return out;\n\
    }\n";

/// 深度で前後を分ける描画の関数。2 つの印のフラグメント関数は、早い深度の試験の指定の有無だけが違う。
/// 印を書く位置は描画先の内の画素の位置なので、幅 × 高さ個の要素に収まる。
/// `MARK_ROW_PIXELS` はコンパイルの前に描画先の幅で定義する。
const MARK_SHADERS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    vertex float4 bare_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]]) {\n\
        return points[id];\n\
    }\n\
    fragment float4 white_fragment() { return float4(1.0); }\n\
    inline void mark(float4 position, device uint* marks) {\n\
        marks[uint(position.y) * MARK_ROW_PIXELS + uint(position.x)] = 0xffffffffu;\n\
    }\n\
    [[early_fragment_tests]] fragment float4 early_mark_fragment(\n\
        float4 position [[position]], device uint* marks [[buffer(0)]]) {\n\
        mark(position, marks);\n\
        return float4(1.0);\n\
    }\n\
    fragment float4 plain_mark_fragment(\n\
        float4 position [[position]], device uint* marks [[buffer(0)]]) {\n\
        mark(position, marks);\n\
        return float4(1.0);\n\
    }\n";

fn new_graphics_device() -> MetalDevice {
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
    created.graphics_enabled = true;
    created
}

fn msl<'a>(source: &'a str, entry_point: &'a str) -> PipelineInput<'a> {
    PipelineInput::Msl {
        source,
        entry_point,
    }
}

/// 描画の表の件数・compute の表の件数・次に払い出す番号。
fn tables(device: &MetalDevice) -> (usize, usize, u64) {
    let pipelines = device.lock_pipelines();
    (
        pipelines.render.len(),
        pipelines.map.len(),
        pipelines.next_id.load(Ordering::SeqCst),
    )
}

/// 3 つの鍵の答えが、device の GPU family と MSL の版から決まる値と一致する。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_three_features_answer_as_the_table_says() {
    // GPU family は背後実装の捕捉を通さず device に直接問う。MSL の版は背後実装と同じ
    // `msl_version_for_macos` で OS の版から引くので、その版の表の誤りはこの試験では分からない。
    let raw = MTLCreateSystemDefaultDevice().expect("default device");
    let apple7 = raw.supportsFamily(MTLGPUFamily::Apple7);
    let apple10 = raw.supportsFamily(MTLGPUFamily::Apple10);
    let os = NSProcessInfo::processInfo().operatingSystemVersion();
    let msl_version = msl_version_for_macos(os.majorVersion, os.minorVersion);

    let by_runtime = |met: bool| {
        let (level, reason) = if met {
            (CapabilityLevel::S2, None)
        } else {
            (
                CapabilityLevel::Unsupported,
                Some(UnsupportedReason::NotSupported),
            )
        };
        (level, reason, Some(CapabilityEvidence::RuntimeApi))
    };
    let expected = [
        (
            FEATURE_SHADER_EARLY_DEPTH_TEST,
            (
                CapabilityLevel::S1,
                None,
                Some(CapabilityEvidence::StaticVendorTable),
            ),
        ),
        (
            FEATURE_SHADER_BARYCENTRICS,
            by_runtime(apple7 && msl_version >= Some((2, 3))),
        ),
        (
            FEATURE_SHADER_PER_VERTEX,
            by_runtime(apple10 && msl_version >= Some((4, 0))),
        ),
    ];

    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("request");
        for (key, want) in expected {
            let q = device.query_ex(key);
            println!(
                "query: profile={profile:?} feature={} level={:?} reason={:?} evidence={:?}",
                key.0, q.level, q.unsupported_reason, q.evidence
            );
            assert_eq!(
                (q.level, q.unsupported_reason, q.evidence),
                want,
                "{profile:?} {key:?}"
            );
            assert_eq!(device.query(key), q.level, "{profile:?} {key:?}");
        }
    }
}

/// 画素の中心の重心座標を `Rgba8Unorm` にした、行が上からの画素の列。
/// 成分の並びは頂点の並びと同じで、画面の外を切り落とす前の `COVERING` に対する値。
fn barycentric_reference() -> Vec<u8> {
    let (width, height) = (f64::from(WIDTH), f64::from(HEIGHT));
    let unorm = |v: f64| (v * 255.0).round() as u8;
    let mut pixels = Vec::new();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let b1 = (f64::from(x) + 0.5) / (2.0 * width);
            let b2 = (1.0 - (f64::from(y) + 0.5) / height) / 2.0;
            let b0 = 1.0 - b1 - b2;
            pixels.extend([unorm(b0), unorm(b1), unorm(b2), 255]);
        }
    }
    pixels
}

/// 画面全体に描いた重心座標の色が、CPU の計算と `T3` で一致する。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn barycentric_coordinates_match_the_cpu_reference() {
    let device = new_graphics_device();
    assert_eq!(
        device.query(FEATURE_SHADER_BARYCENTRICS),
        CapabilityLevel::S2,
        "this check needs a device with barycentric coordinates"
    );
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let wait = |token| assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));

    let vertices = device.allocate(16 * 3, usage).expect("vertex buffer");
    let bytes: Vec<u8> = COVERING
        .iter()
        .flatten()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    device.upload(&vertices, 0, &bytes).expect("upload");
    let pipeline = device
        .create_render_pipeline(
            msl(BARYCENTRIC_SHADERS, "bare_vertex"),
            msl(BARYCENTRIC_SHADERS, "barycentric_fragment"),
            &BindingLayout::new(vec![0]),
        )
        .expect("render pipeline");
    let target = device
        .create_offscreen_target(WIDTH, HEIGHT, PixelFormat::Rgba8Unorm)
        .expect("color target");
    let mut drawing = device.create_render_encoder(&target);
    assert_eq!(device.draw(&mut drawing, &pipeline, &vertices, 3), Ok(()));
    wait(device.submit_render(drawing, &[]).expect("draw"));

    let byte_len = u64::from(WIDTH) * u64::from(HEIGHT) * 4;
    let dst = device.allocate(byte_len, usage).expect("destination");
    let mut copying = device.create_encoder();
    assert_eq!(
        device.copy_target_to_buffer(&mut copying, &target, &dst, 0),
        Ok(())
    );
    wait(device.submit(copying, &[]).expect("copy"));
    let actual = device
        .download_blocking(&dst, 0, byte_len)
        .expect("download");

    let expected = barycentric_reference();
    let (width, height) = (WIDTH as usize, HEIGHT as usize);
    let comparison = compare_pixels(
        PixelView::new(&expected, width, height).expect("reference view"),
        PixelView::new(&actual, width, height).expect("actual view"),
        T3,
    )
    .expect("same size");
    println!(
        "barycentric: compared={} near={} max_channel_diff={} first_beyond_near={:?}",
        comparison.compared(),
        comparison.near(),
        comparison.max_channel_diff(),
        comparison.first_beyond_near()
    );
    let outlier = comparison.first_beyond_near().map(|at| {
        let range = at * 4..at * 4 + 4;
        (at, &expected[range.clone()], &actual[range])
    });
    assert!(
        comparison.is_match(),
        "(pixel, expected, actual) = {outlier:?}"
    );
}

/// 早い深度の試験の指定と深度の出力を併せ持つ関数は、拒まれるか作られるかのどちらかで、表がその結果と合う。
/// 結果は標準出力に 1 行出す（値は決めない）。片方だけの関数はどちらも作れる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn an_early_test_with_a_depth_output_is_observed_at_creation() {
    let device = new_graphics_device();
    let create = |source, entry_point| {
        device.create_render_pipeline_with_depth(
            msl(SINGLE_SHADERS, "bare_vertex"),
            msl(source, entry_point),
            &BindingLayout::new(vec![0]),
            DepthFormat::Depth32Float,
        )
    };
    create(SINGLE_SHADERS, "early_fragment").expect("early tests only");
    create(SINGLE_SHADERS, "depth_output_fragment").expect("depth output only");
    let before = tables(&device);
    assert_eq!(before, (2, 0, 3));

    let created = create(COMBINED_SHADER, "early_depth_fragment");
    let (outcome, kind, reason) = match &created {
        Ok(_) => ("created", "-", "-"),
        Err(ContractError::ArtifactRejected { kind, reason }) => {
            ("rejected", *kind, reason.lines().next().unwrap_or(""))
        }
        Err(other) => panic!("expected a pipeline or a rejection, got {other:?}"),
    };
    // 後の照らしが失敗しても結果が残るように、先に出す。
    println!("early_with_depth: outcome={outcome} kind={kind} reason={reason}");
    let after = match &created {
        Ok(_) => (3, 0, 4),
        Err(e) => {
            assert!(matches!(kind, "msl" | "render-pipeline"), "{e:?}");
            before
        }
    };
    assert_eq!(tables(&device), after, "{outcome}");

    create(SINGLE_SHADERS, "early_fragment").expect("early tests only, again");
    assert_eq!(tables(&device), (after.0 + 1, 0, after.2 + 1));
}

/// 記録先の fragment 側の index 0 にバッファを設定し、記録先が使うバッファとして載せる。
/// 公開の描画の口には fragment への束縛が無いので、記録先の表から encoder を引いて設定する。
fn bind_fragment_buffer(device: &MetalDevice, encoder: &RenderEncoder, buffer: &BufferHandle) {
    assert_eq!(buffer.__backend_device_id(), device.id);
    assert_eq!(buffer.__backend_generation(), device.current_generation());
    // バッファの表の錠は複製の間だけ持ち、記録先の表の錠と重ねない。
    let (raw, len) = {
        let buffers = device.lock_buffers();
        let entry = buffers
            .map
            .get(&buffer.__backend_id())
            .expect("buffer entry");
        (entry.buffer.clone(), entry.allocation_len)
    };
    // `MARK_SHADERS` が書く範囲は、描画先の画素ごとに 4 バイト。
    assert!(len >= u64::from(WIDTH) * u64::from(HEIGHT) * 4);
    let mut table = device.lock_render_encoders();
    let entry = table
        .map
        .get_mut(&encoder.__backend_id())
        .expect("render recording");
    // SAFETY: バッファは表から複製した生きた `Retained` で、下で記録先が保持する欄と使うバッファの欄に入れ、
    // 投入の生存の照らしと寿命に載る。offset は 0。index の 0 はバッファの引数の範囲 0〜30 に入る。
    // GPU はこのバッファに `uint` を書く。書く位置が内に収まるのは、固定のシェーダー（`MARK_SHADERS`）と、
    // 上の `assert` で照らした幅 × 高さ × 4 バイト以上の長さによる。CPU は投入の完了の後にだけ読む。
    // 表に在る記録先はまだ `endEncoding` していない。encoder への設定は記録先の表の錠を持つ間にだけ行う。
    unsafe {
        entry
            .encoder
            .setFragmentBuffer_offset_atIndex(Some(&raw), 0, 0);
    }
    push_unique(&mut entry.bound_buffers, &raw);
    let used = (buffer.__backend_id(), buffer.__backend_generation());
    if !entry.used_buffers.contains(&used) {
        entry.used_buffers.push(used);
    }
}

/// 左半分に手前の深度を書いてから、画面全体の奥に `mark_fragment` を描き、印のバッファを読む。
/// 左半分のフラグメントは深度の試験（`Less`）で落ちる。
fn marks_behind_the_depth(device: &MetalDevice, mark_fragment: &str) -> Vec<u8> {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let wait = |token| assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
    let source = format!("#define MARK_ROW_PIXELS {WIDTH}u\n{MARK_SHADERS}");
    let pipeline = |fragment| {
        device
            .create_render_pipeline_with_depth(
                msl(&source, "bare_vertex"),
                msl(&source, fragment),
                &BindingLayout::new(vec![0]),
                DepthFormat::Depth32Float,
            )
            .expect("render pipeline with depth")
    };
    let covering_at = |z: f32| {
        let handle = device.allocate(16 * 3, usage).expect("vertex buffer");
        let bytes: Vec<u8> = COVERING
            .iter()
            .flat_map(|[x, y, _, w]| [*x, *y, z, *w])
            .flat_map(f32::to_ne_bytes)
            .collect();
        device.upload(&handle, 0, &bytes).expect("upload");
        handle
    };

    let byte_len = u64::from(WIDTH) * u64::from(HEIGHT) * 4;
    let marks = device.allocate(byte_len, usage).expect("mark buffer");
    let zeros = vec![0; usize::try_from(byte_len).expect("mark length")];
    device.upload(&marks, 0, &zeros).expect("clear marks");
    let (color, depth) = device
        .create_offscreen_target_with_depth(
            WIDTH,
            HEIGHT,
            PixelFormat::Rgba8Unorm,
            DepthConfig {
                format: DepthFormat::Depth32Float,
                clear_value: 1.0,
                compare: CompareFunction::Less,
                write_enabled: true,
            },
        )
        .expect("color and depth targets");
    let mut drawing = device.create_render_encoder_with_depth(&color, &depth, [0.0; 4]);
    let scissor = |width| ScissorRect {
        x: 0,
        y: 0,
        width,
        height: HEIGHT,
    };

    assert_eq!(
        device.set_scissor_rect(&mut drawing, scissor(WIDTH / 2)),
        Ok(())
    );
    let near = pipeline("white_fragment");
    assert_eq!(
        device.draw(&mut drawing, &near, &covering_at(0.25), 3),
        Ok(())
    );
    assert_eq!(
        device.set_scissor_rect(&mut drawing, scissor(WIDTH)),
        Ok(())
    );
    bind_fragment_buffer(device, &drawing, &marks);
    let far = pipeline(mark_fragment);
    assert_eq!(
        device.draw(&mut drawing, &far, &covering_at(0.75), 3),
        Ok(())
    );
    wait(device.submit_render(drawing, &[]).expect("draw"));
    device
        .download_blocking(&marks, 0, byte_len)
        .expect("download")
}

/// 早い深度の試験を指定した関数は、深度で落ちる画素でバッファへ書かない。
/// 指定の無い関数の結果は実装に任されているので、出力に出すだけで照らさない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_fragment_behind_the_depth_does_not_write_with_early_tests() {
    let device = new_graphics_device();
    let (width, height) = (WIDTH as usize, HEIGHT as usize);
    let expected: Vec<u8> = (0..width * height)
        .flat_map(|at| {
            if at % width < width / 2 {
                [0; 4]
            } else {
                [255; 4]
            }
        })
        .collect();
    let compare = |actual: &[u8]| {
        compare_pixels_exact(
            PixelView::new(&expected, width, height).expect("reference view"),
            PixelView::new(actual, width, height).expect("actual view"),
        )
        .expect("same size")
    };

    let plain = compare(&marks_behind_the_depth(&device, "plain_mark_fragment"));
    println!(
        "without early tests: compared={} mismatched={} first_mismatch={:?}",
        plain.compared(),
        plain.mismatched(),
        plain.first_mismatch()
    );

    let early = compare(&marks_behind_the_depth(&device, "early_mark_fragment"));
    assert!(
        early.is_match(),
        "mismatched={} first_mismatch={:?}",
        early.mismatched(),
        early.first_mismatch()
    );
}
