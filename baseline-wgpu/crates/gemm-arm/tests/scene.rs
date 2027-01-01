//! 描画の参照の経路（`scene`。TASK-164 のポインタ）の試験。
//!
//! WGSL の解析・検証と、書き出す先の確かめ（無い先を断る・上書きしない）は device を使わない。
//! 2 枚を描く試験は device が要るので `#[ignore]`。

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use baseline_wgpu_gemm_arm::scene::{
    DEPTH_IMAGE_FILE, IMAGE_BYTES, MATRIX_FILE, NO_DEPTH_IMAGE_FILE, SCENE_FRAGMENT_ENTRY,
    SCENE_VERTEX_ENTRY, SCENE_WGSL, SceneBackend, SceneError, VERTEX_FILE, render_scene,
    write_scene_reference,
};
use wgpu::naga::ShaderStage;
use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};

const FILES: [&str; 4] = [
    DEPTH_IMAGE_FILE,
    NO_DEPTH_IMAGE_FILE,
    VERTEX_FILE,
    MATRIX_FILE,
];

#[test]
fn wgsl_passes_without_capabilities_and_has_the_two_entries() {
    let module = wgpu::naga::front::wgsl::parse_str(SCENE_WGSL).expect("parse");
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .expect("validate");
    let entries: Vec<_> = module
        .entry_points
        .iter()
        .map(|e| (e.stage, e.name.as_str()))
        .collect();
    assert_eq!(
        entries,
        [
            (ShaderStage::Vertex, SCENE_VERTEX_ENTRY),
            (ShaderStage::Fragment, SCENE_FRAGMENT_ENTRY),
        ]
    );
}

/// この試験だけが使う空のディレクトリを作る。既にあれば失敗する。
fn new_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("scene-{label}-{}-{nanos}", std::process::id()));
    fs::create_dir(&dir).expect("new directory");
    dir
}

#[test]
fn an_existing_output_file_is_kept_and_nothing_else_is_written() {
    // 4 つのどれが先にあっても断る。
    for (index, existing) in FILES.iter().enumerate() {
        let dir = new_dir(&format!("exists-{index}"));
        fs::write(dir.join(existing), b"kept").expect("seed");
        let result = write_scene_reference(&dir, SceneBackend::Metal);
        assert!(
            matches!(result, Err(SceneError::OutputExists)),
            "{existing}"
        );
        assert_eq!(fs::read(dir.join(existing)).expect("read"), b"kept");
        for other in FILES.iter().filter(|name| *name != existing) {
            assert!(!dir.join(other).exists(), "{other}");
        }
    }
}

#[test]
fn a_missing_or_non_directory_output_is_rejected() {
    let dir = new_dir("not-a-directory");
    let file = dir.join("plain-file");
    fs::write(&file, b"kept").expect("seed");
    for output in [dir.join("missing"), file.clone()] {
        let result = write_scene_reference(&output, SceneBackend::Metal);
        assert!(matches!(result, Err(SceneError::Write)), "{result:?}");
    }
    assert!(!dir.join("missing").exists());
    assert_eq!(fs::read(&file).expect("read"), b"kept");
}

/// macOS では Metal、ほかの OS では Vulkan（bin の `--vulkan` と同じ背後実装）で描く。
#[test]
#[ignore = "needs a Metal or Vulkan adapter"]
fn renders_two_images_that_differ() {
    let backend = if cfg!(target_os = "macos") {
        SceneBackend::Metal
    } else {
        SceneBackend::Vulkan
    };
    let images = render_scene(backend).expect("render");
    assert_eq!(images.with_depth.len(), IMAGE_BYTES);
    assert_eq!(images.without_depth.len(), IMAGE_BYTES);
    for image in [&images.with_depth, &images.without_depth] {
        // 左上の隅は球の外なので、消去の色が残る。
        let pixels = image.as_chunks::<4>().0;
        let drawn = pixels.iter().filter(|p| **p != pixels[0]).count();
        println!("drawn pixels: {drawn} / {}", pixels.len());
        assert!(drawn > 0 && drawn < pixels.len());
    }
    let different = images
        .with_depth
        .as_chunks::<4>()
        .0
        .iter()
        .zip(images.without_depth.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count();
    println!("pixels that differ between depth and no depth: {different}");
    assert!(different > 0);
}
