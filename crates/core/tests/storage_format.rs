//! `StorageFormat` と `TextureFormat` の写しを公開の口だけから照らす試験（TASK-2401 のポインタ）。device は要らない。

use fandhe_silicon_core::storage_format::StorageFormat;
use fandhe_silicon_core::texture_format::TextureFormat;
use std::collections::HashSet;

/// 格納形式の値の全部。実装の `match` とは別にここで並べる。
const ALL: [StorageFormat; 41] = [
    StorageFormat::R8Unorm,
    StorageFormat::R8Snorm,
    StorageFormat::R8Uint,
    StorageFormat::R8Sint,
    StorageFormat::R16Uint,
    StorageFormat::R16Sint,
    StorageFormat::R16Unorm,
    StorageFormat::R16Snorm,
    StorageFormat::R16Float,
    StorageFormat::Rg8Unorm,
    StorageFormat::Rg8Snorm,
    StorageFormat::Rg8Uint,
    StorageFormat::Rg8Sint,
    StorageFormat::R32Uint,
    StorageFormat::R32Sint,
    StorageFormat::R32Float,
    StorageFormat::Rg16Uint,
    StorageFormat::Rg16Sint,
    StorageFormat::Rg16Unorm,
    StorageFormat::Rg16Snorm,
    StorageFormat::Rg16Float,
    StorageFormat::Rgba8Unorm,
    StorageFormat::Rgba8Snorm,
    StorageFormat::Rgba8Uint,
    StorageFormat::Rgba8Sint,
    StorageFormat::Bgra8Unorm,
    StorageFormat::Rgb10a2Uint,
    StorageFormat::Rgb10a2Unorm,
    StorageFormat::Rg11b10Ufloat,
    StorageFormat::R64Uint,
    StorageFormat::Rg32Uint,
    StorageFormat::Rg32Sint,
    StorageFormat::Rg32Float,
    StorageFormat::Rgba16Uint,
    StorageFormat::Rgba16Sint,
    StorageFormat::Rgba16Unorm,
    StorageFormat::Rgba16Snorm,
    StorageFormat::Rgba16Float,
    StorageFormat::Rgba32Uint,
    StorageFormat::Rgba32Sint,
    StorageFormat::Rgba32Float,
];

#[test]
fn every_storage_format_round_trips_to_the_same_name() {
    let mut seen = HashSet::new();
    for storage in ALL {
        let texture = TextureFormat::from(storage);
        assert_eq!(format!("{texture:?}"), format!("{storage:?}"));
        assert_eq!(texture.to_storage_format(), Some(storage), "{storage:?}");
        assert!(seen.insert(texture), "{storage:?} is listed twice");
    }
    assert_eq!(seen.len(), 41);
}

#[test]
fn every_other_texture_format_has_no_storage_format() {
    let listed: HashSet<TextureFormat> = ALL.into_iter().map(TextureFormat::from).collect();
    let mut without = 0;
    let mut astc = 0;
    for &format in TextureFormat::all() {
        if listed.contains(&format) {
            continue;
        }
        assert_eq!(format.to_storage_format(), None, "{format:?}");
        without += 1;
        if matches!(format, TextureFormat::Astc { .. }) {
            astc += 1;
        }
    }
    assert_eq!(astc, 42);
    assert_eq!(without, TextureFormat::all().len() - ALL.len());
}
