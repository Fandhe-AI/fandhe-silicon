//! Metal の背後実装の描画の出力を、参照の画像とバイト単位で照らす試験（TASK-164 のポインタ）。
//!
//! 参照は比較基準の別 workspace の bin `scene-reference` が書いた 4 ファイルのディレクトリで、環境変数
//! `FANDHE_SILICON_SCENE_REFERENCE_DIR` で受ける。画像はリポジトリに置かない。場所が無い・読めない・大きさが違う・
//! 入力のバイト列がこの試験の入力と違うときは、飛ばさずに失敗する。
//! 同じ入力を続けて描いた出力が、参照と互いに一致することも照らす（TASK-1339 のポインタ）。
//! 描く部分は crate の中の単体試験に置く（`tests/` のビルドでは描画の投入が `Unsupported` になる）。
//! 参照の受け取りと画素の比べは device を使わないので、どの OS でも試験する。

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use fandhe_silicon_core::parity::draw_inputs::{
    DRAW_MATRIX_BYTES, DRAW_TARGET_HEIGHT, DRAW_TARGET_WIDTH, DRAW_VERTEX_BYTES, draw_matrix_bytes,
    draw_vertex_bytes,
};
use fandhe_silicon_core::parity::pixel::{CHANNELS_PER_PIXEL, PixelView, compare_pixels_exact};

use crate::metal_flow_device_tests::ReadFailure;

/// 頂点と行列のファイル名。書く側（`scene-reference`）と同じ名前。
const VERTEX_FILE: &str = "vertices.bin";
const MATRIX_FILE: &str = "matrix.bin";
/// 画像 1 枚のバイト数（`Rgba8Unorm`、行優先、詰め物なし）。
const IMAGE_BYTES: usize =
    DRAW_TARGET_WIDTH as usize * DRAW_TARGET_HEIGHT as usize * CHANNELS_PER_PIXEL;
/// 同じ入力を続けて描く回数。
const RUNS: usize = 5;

/// 描くパイプラインと描画先の組。組が増えたら、分岐の全部に足す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DrawSet {
    /// 深度つき（`Depth32Float`・`Less`・書き込みあり）。
    Depth,
}

impl DrawSet {
    /// この組の参照の画像のファイル名。
    const fn image_file(self) -> &'static str {
        match self {
            Self::Depth => "depth.rgba",
        }
    }
}

/// 参照を受け取れない理由。持つのはファイル名だけで、場所と中身は持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReferenceFailure {
    /// 環境変数が無いか空。
    DirectoryNotGiven,
    /// ファイルが無いか、通常のファイルでないか、読めない。
    Unreadable(&'static str),
    /// 長さが違う。
    WrongSize(&'static str),
    /// 参照を作った入力が、この試験の入力と違う。
    InputDiffers(&'static str),
}

/// 照合に使う入力と参照の画像。
#[derive(Debug)]
struct Reference {
    vertices: Vec<u8>,
    matrix: Vec<u8>,
    image: Vec<u8>,
}

/// 参照のディレクトリを受け取り、入力の一致を確かめてから画像を返す。
///
/// `read` は場所と長さの上限を受けて中身を返す（試験の外では [`read_limited`]）。
fn load_reference(
    directory: Option<OsString>,
    set: DrawSet,
    read: impl Fn(&Path, u64) -> Result<Vec<u8>, ReadFailure>,
) -> Result<Reference, ReferenceFailure> {
    let directory = directory
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or(ReferenceFailure::DirectoryNotGiven)?;
    let exact = |name: &'static str, len: usize| {
        let bytes = read(&directory.join(name), len as u64).map_err(|failure| match failure {
            ReadFailure::Unreadable => ReferenceFailure::Unreadable(name),
            ReadFailure::TooLarge => ReferenceFailure::WrongSize(name),
        })?;
        if bytes.len() != len {
            return Err(ReferenceFailure::WrongSize(name));
        }
        Ok(bytes)
    };
    // 入力が違えば画像の差は描画の差ではないので、画像より先に照らす。
    let vertices = draw_vertex_bytes().expect("vertex bytes");
    if exact(VERTEX_FILE, DRAW_VERTEX_BYTES)? != vertices {
        return Err(ReferenceFailure::InputDiffers(VERTEX_FILE));
    }
    let matrix = draw_matrix_bytes().to_vec();
    if exact(MATRIX_FILE, DRAW_MATRIX_BYTES)? != matrix {
        return Err(ReferenceFailure::InputDiffers(MATRIX_FILE));
    }
    let image = exact(set.image_file(), IMAGE_BYTES)?;
    Ok(Reference {
        vertices,
        matrix,
        image,
    })
}

/// 2 枚の画像をバイト単位で比べる。違えば、違う画素の数・最初の位置・差の最大を持つ文を返す（画素の値は出さない）。
fn compare_images(
    reference: &[u8],
    actual: &[u8],
    width: usize,
    height: usize,
) -> Result<(), String> {
    let view = |data| PixelView::new(data, width, height).map_err(|e| e.to_string());
    let result =
        compare_pixels_exact(view(reference)?, view(actual)?).map_err(|e| e.to_string())?;
    let Some(first) = result.first_mismatch() else {
        return Ok(());
    };
    let max_diff = reference
        .iter()
        .zip(actual)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    Err(format!(
        "pixels differ: mismatched={} of {}, first=(x={}, y={}), max_channel_diff={max_diff}",
        result.mismatched(),
        result.compared(),
        first % width,
        first / width,
    ))
}

/// `RUNS` 回分の画像を、全部は参照と、2 回目以降は 1 回目とも、バイト単位で比べる。
///
/// 枚数が `RUNS` でなければ失敗する。違えば、何回目をどれと比べたかを先頭に置いた文を返す。
fn compare_runs(
    reference: &[u8],
    runs: &[Vec<u8>],
    width: usize,
    height: usize,
) -> Result<(), String> {
    if runs.len() != RUNS {
        return Err(format!("expected {RUNS} images, got {}", runs.len()));
    }
    for (index, actual) in runs.iter().enumerate() {
        let run = index + 1;
        if index > 0 {
            compare_images(&runs[0], actual, width, height)
                .map_err(|e| format!("run {run} against run 1: {e}"))?;
        }
        compare_images(reference, actual, width, height)
            .map_err(|e| format!("run {run} against the reference: {e}"))?;
    }
    Ok(())
}

/// device を使わない部品の試験。読み込みは、ファイル名ごとの中身を返す閉包に差し替える。
mod parts {
    use super::*;

    /// 正しい入力と、全部 0 の画像を返す。`name` のファイルだけは `replaced` を返す。
    fn load_with(
        name: &str,
        replaced: Result<Vec<u8>, ReadFailure>,
    ) -> Result<Reference, ReferenceFailure> {
        load_reference(Some("reference".into()), DrawSet::Depth, |path, limit| {
            let file = path
                .file_name()
                .and_then(|f| f.to_str())
                .expect("file name");
            if file == name {
                return replaced.clone();
            }
            let bytes = match file {
                VERTEX_FILE => draw_vertex_bytes().expect("vertex bytes"),
                MATRIX_FILE => draw_matrix_bytes().to_vec(),
                "depth.rgba" => vec![0; IMAGE_BYTES],
                other => panic!("unexpected file: {other}"),
            };
            assert_eq!(limit, bytes.len() as u64, "{file}");
            Ok(bytes)
        })
    }

    #[test]
    fn a_complete_reference_is_accepted() {
        let reference = load_with("", Ok(Vec::new())).expect("reference");
        assert_eq!(reference.vertices.len(), DRAW_VERTEX_BYTES);
        assert_eq!(reference.matrix.len(), DRAW_MATRIX_BYTES);
        assert_eq!(reference.image.len(), IMAGE_BYTES);
    }

    #[test]
    fn a_missing_directory_is_a_failure() {
        for directory in [None, Some(OsString::new())] {
            let got = load_reference(directory, DrawSet::Depth, |_, _| panic!("must not read"));
            assert_eq!(got.err(), Some(ReferenceFailure::DirectoryNotGiven));
        }
    }

    #[test]
    fn an_unreadable_wrong_sized_or_different_file_is_a_failure() {
        for (name, len) in [
            (VERTEX_FILE, DRAW_VERTEX_BYTES),
            (MATRIX_FILE, DRAW_MATRIX_BYTES),
            ("depth.rgba", IMAGE_BYTES),
        ] {
            let failure = |replaced| load_with(name, replaced).err();
            assert_eq!(
                failure(Err(ReadFailure::Unreadable)),
                Some(ReferenceFailure::Unreadable(name))
            );
            for wrong in [Err(ReadFailure::TooLarge), Ok(vec![0; len - 1])] {
                assert_eq!(failure(wrong), Some(ReferenceFailure::WrongSize(name)));
            }
        }
        for (name, len) in [
            (VERTEX_FILE, DRAW_VERTEX_BYTES),
            (MATRIX_FILE, DRAW_MATRIX_BYTES),
        ] {
            assert_eq!(
                load_with(name, Ok(vec![0; len])).err(),
                Some(ReferenceFailure::InputDiffers(name))
            );
        }
    }

    #[test]
    fn equal_images_pass_and_a_difference_is_counted() {
        let reference = [10u8; 3 * 2 * 4];
        assert_eq!(compare_images(&reference, &reference, 3, 2), Ok(()));
        let mut actual = reference;
        actual[4 * 4 + 1] = 13; // (1, 1)
        actual[5 * 4 + 3] = 3; // (2, 1)
        assert_eq!(
            compare_images(&reference, &actual, 3, 2),
            Err("pixels differ: mismatched=2 of 6, first=(x=1, y=1), max_channel_diff=7".into())
        );
        assert!(compare_images(&reference, &actual[4..], 3, 2).is_err());
    }

    /// 3×2 の参照と、参照と同じ画像の `RUNS` 枚。
    fn same_runs() -> (Vec<u8>, Vec<Vec<u8>>) {
        let reference = vec![10u8; 3 * 2 * 4];
        let runs = vec![reference.clone(); RUNS];
        (reference, runs)
    }

    #[test]
    fn equal_runs_pass_and_a_wrong_count_is_a_failure() {
        let (reference, mut runs) = same_runs();
        assert_eq!(compare_runs(&reference, &runs, 3, 2), Ok(()));
        runs.pop();
        assert_eq!(
            compare_runs(&reference, &runs, 3, 2),
            Err("expected 5 images, got 4".into())
        );
        assert!(compare_runs(&reference, &[], 3, 2).is_err());
        let extra = vec![reference.clone(); RUNS + 1];
        assert!(compare_runs(&reference, &extra, 3, 2).is_err());
    }

    #[test]
    fn one_different_byte_in_any_run_is_a_failure() {
        for changed in 0..RUNS {
            let (reference, mut runs) = same_runs();
            runs[changed][5] ^= 1;
            let message = compare_runs(&reference, &runs, 3, 2).expect_err("must differ");
            // 1 回目が違えば参照との比べが、ほかが違えば 1 回目との比べが先に当たる。
            let expected = if changed == 0 {
                "run 1 against the reference: ".to_owned()
            } else {
                format!("run {} against run 1: ", changed + 1)
            };
            assert!(message.starts_with(&expected), "{message}");
        }
    }

    #[test]
    fn equal_runs_that_differ_from_the_reference_are_a_failure() {
        let (mut reference, runs) = same_runs();
        reference[0] ^= 1;
        let message = compare_runs(&reference, &runs, 3, 2).expect_err("must differ");
        assert!(
            message.starts_with("run 1 against the reference: "),
            "{message}"
        );
    }
}

/// Metal の device で描いて照らす試験。
#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::execution::{BindingLayout, ConstantBinding, PipelineInput};
    use fandhe_silicon_core::graphics::{CompareFunction, DepthConfig, DepthFormat, PixelFormat};
    use fandhe_silicon_core::hash::sha256_bytes;
    use fandhe_silicon_core::memory::BufferUsage;
    use fandhe_silicon_core::parity::draw_inputs::{
        DRAW_CLEAR_COLOR, DRAW_CLEAR_DEPTH, DRAW_VERTEX_COUNT, DRAW_VERTEX_STRIDE,
    };

    use super::*;
    use crate::backend_metal::MetalDeviceProvider;
    use crate::metal_flow_device_tests::read_limited;

    /// 参照の 4 ファイルがあるディレクトリを渡す環境変数。
    const REFERENCE_DIR_ENV: &str = "FANDHE_SILICON_SCENE_REFERENCE_DIR";
    const WAIT_LIMIT: Duration = Duration::from_secs(60);

    /// 頂点の構造体は詰め物なしの 32 バイト。slot 0 が頂点、slot 1 が `射影 × 視点` の行列。
    const SHADERS: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        struct Vertex { packed_float3 position; packed_float3 normal; float2 uv; };\n\
        struct VertexOutput { float4 position [[position]]; float3 color; };\n\
        vertex VertexOutput vs_main(uint id [[vertex_id]],\n\
                                    const device Vertex* vertices [[buffer(0)]],\n\
                                    constant float4x4& view_proj [[buffer(1)]]) {\n\
            VertexOutput out;\n\
            out.position = view_proj * float4(float3(vertices[id].position), 1.0);\n\
            out.color = float3(vertices[id].normal) * 0.5 + float3(0.5);\n\
            return out;\n\
        }\n\
        fragment float4 fs_main(VertexOutput in [[stage_in]]) {\n\
            return float4(in.color, 1.0);\n\
        }\n";

    fn msl(entry_point: &str) -> PipelineInput<'_> {
        PipelineInput::Msl {
            source: SHADERS,
            entry_point,
        }
    }

    /// `set` の組で 1 枚描き、バッファへ写して読み戻す。読み戻した後に、バッファと描画先を手放す。
    fn draw(device: &dyn Device, set: DrawSet, vertices: &[u8], matrix: &[u8]) -> Vec<u8> {
        // 製品の照らしは 1 頂点 4 バイトの下限だけなので、シェーダーが読む長さはここで確かめる。
        assert_eq!(vertices.len(), DRAW_VERTEX_COUNT * DRAW_VERTEX_STRIDE);
        assert_eq!(matrix.len(), DRAW_MATRIX_BYTES);

        let graphics = device.graphics().expect("graphics ops");
        let memory = device.memory();
        let queue = device.queue();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let vertex_buffer = memory
            .allocate(vertices.len() as u64, usage)
            .expect("vertex buffer");
        memory
            .upload(&vertex_buffer, 0, vertices)
            .expect("upload vertices");
        let destination = memory
            .allocate(
                IMAGE_BYTES as u64,
                BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            )
            .expect("destination buffer");

        let (color, depth, pipeline) = match set {
            DrawSet::Depth => {
                let (color, depth) = graphics
                    .create_offscreen_target_with_depth(
                        DRAW_TARGET_WIDTH,
                        DRAW_TARGET_HEIGHT,
                        PixelFormat::Rgba8Unorm,
                        DepthConfig {
                            format: DepthFormat::Depth32Float,
                            clear_value: DRAW_CLEAR_DEPTH,
                            compare: CompareFunction::Less,
                            write_enabled: true,
                        },
                    )
                    .expect("color and depth targets");
                let pipeline = graphics
                    .create_render_pipeline_with_depth(
                        msl("vs_main"),
                        msl("fs_main"),
                        &BindingLayout::new(vec![0, 1]),
                        DepthFormat::Depth32Float,
                    )
                    .expect("render pipeline");
                (color, depth, pipeline)
            }
        };

        let mut encoder =
            graphics.create_render_encoder_with_depth(&color, &depth, DRAW_CLEAR_COLOR);
        graphics
            .draw_ex(
                &mut encoder,
                &pipeline,
                &vertex_buffer,
                u32::try_from(DRAW_VERTEX_COUNT).expect("vertex count"),
                &[ConstantBinding::new(1, matrix)],
            )
            .expect("draw");
        let token = graphics.submit_render(encoder, &[]).expect("submit render");
        queue
            .wait_blocking(token, Some(WAIT_LIMIT))
            .expect("render completes");

        let mut copy = queue.create_encoder();
        graphics
            .copy_target_to_buffer(&mut copy, &color, &destination, 0)
            .expect("record copy");
        let token = queue.submit(copy, &[]).expect("submit copy");
        queue.wait_blocking(token, None).expect("copy completes");
        let image = memory
            .download_blocking(&destination, 0, IMAGE_BYTES as u64)
            .expect("download");
        memory.free(destination);
        memory.free(vertex_buffer);
        graphics.destroy_offscreen_target(color);
        graphics.destroy_offscreen_target(depth);
        image
    }

    /// 参照を読み、その入力で描ける device を返す。参照が使えないときは、device に触れる前に失敗する。
    fn reference_and_device(set: DrawSet) -> (Reference, Box<dyn Device>) {
        let reference = load_reference(std::env::var_os(REFERENCE_DIR_ENV), set, read_limited)
            .unwrap_or_else(|e| panic!("the reference is not usable: {e:?}"));
        let device = MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::Graphics,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .unwrap_or_else(|e| panic!("request must succeed: {e:?}"));
        (reference, device)
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn depth_tested_draw_matches_the_reference_byte_for_byte() {
        let set = DrawSet::Depth;
        let (reference, device) = reference_and_device(set);

        let actual = draw(&*device, set, &reference.vertices, &reference.matrix);

        let compared = compare_images(
            &reference.image,
            &actual,
            DRAW_TARGET_WIDTH as usize,
            DRAW_TARGET_HEIGHT as usize,
        );
        if let Err(message) = compared {
            panic!("{message}");
        }
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn repeated_depth_tested_draws_are_byte_for_byte_identical() {
        let set = DrawSet::Depth;
        let (reference, device) = reference_and_device(set);

        // 1 つの device で順に描く。`draw` は描画の投入の完了を待ってから返る。
        let runs: Vec<Vec<u8>> = (0..RUNS)
            .map(|_| draw(&*device, set, &reference.vertices, &reference.matrix))
            .collect();
        for (index, image) in runs.iter().enumerate() {
            let digest: String = sha256_bytes(image)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            eprintln!("run {} sha256={digest}", index + 1);
        }

        let compared = compare_runs(
            &reference.image,
            &runs,
            DRAW_TARGET_WIDTH as usize,
            DRAW_TARGET_HEIGHT as usize,
        );
        if let Err(message) = compared {
            panic!("{message}");
        }
    }
}
