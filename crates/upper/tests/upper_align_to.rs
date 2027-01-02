//! 上の層の `util`（`align_to`・`AlignTo` と、形式の型の再公開）を公開の口から照らす試験（TASK-2401 のポインタ）。device は要らない。

use fandhe_silicon_upper::util::{AlignTo, StorageFormat, TextureFormat, align_to};

/// 同じ場面を 3 つの型に当てる。関数の形とメソッドの形の両方を照らす。
macro_rules! align_to_cases {
    ($name:ident, $t:ty) => {
        #[test]
        fn $name() {
            let cases: [($t, $t, Option<$t>); 13] = [
                (253, 16, Some(256)),
                (256, 16, Some(256)),
                (0, 16, Some(0)),
                (10, 3, Some(12)),
                (12, 3, Some(12)),
                (<$t>::MAX, 1, Some(<$t>::MAX)),
                (0, <$t>::MAX, Some(0)),
                (1, <$t>::MAX, Some(<$t>::MAX)),
                (<$t>::MAX, 2, None),
                (<$t>::MAX - 14, 16, None),
                (<$t>::MAX - 15, 16, Some(<$t>::MAX - 15)),
                (253, 0, None),
                (0, 0, None),
            ];
            for (value, alignment, expected) in cases {
                assert_eq!(
                    align_to(value, alignment),
                    expected,
                    "{value} to {alignment}"
                );
                assert_eq!(
                    AlignTo::align_to(value, alignment),
                    expected,
                    "{value} to {alignment}"
                );
            }
        }
    };
}

align_to_cases!(align_to_u32, u32);
align_to_cases!(align_to_u64, u64);
align_to_cases!(align_to_usize, usize);

/// `util` の型は core の型そのもの（同じ型なので、core の写しがそのまま使える）。
#[test]
fn util_formats_are_the_core_types() {
    let storage: fandhe_silicon_core::storage_format::StorageFormat = StorageFormat::Rgba8Unorm;
    let texture: fandhe_silicon_core::texture_format::TextureFormat = TextureFormat::from(storage);
    assert_eq!(texture.to_storage_format(), Some(StorageFormat::Rgba8Unorm));
}
