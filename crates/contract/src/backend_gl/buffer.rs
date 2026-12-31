//! バッファの用途から、GL の target・確保の方式・旗を選ぶ子モジュール（TASK-2646 のポインタ）。
//!
//! GL は呼ばない。`Current` を受け取らないので、断った確保は GL に届かない。

#![forbid(unsafe_code)]

use fandhe_silicon_core::memory::BufferUsage;

/// `glBufferStorage` を足す拡張。どちらか 1 つで足りる。
const STORAGE_EXTENSIONS: [&str; 2] = ["GL_ARB_buffer_storage", "GL_EXT_buffer_storage"];

const GL_MAP_READ_BIT: u32 = 0x0001;
const GL_MAP_WRITE_BIT: u32 = 0x0002;
const GL_MAP_FLUSH_EXPLICIT_BIT: u32 = 0x0010;
const GL_MAP_PERSISTENT_BIT: u32 = 0x0040;
const GL_MAP_COHERENT_BIT: u32 = 0x0080;
const GL_DYNAMIC_STORAGE_BIT: u32 = 0x0100;

/// バッファを束縛する target。値は GL の番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Target {
    /// `GL_ARRAY_BUFFER`。
    Array = 0x8892,
    /// `GL_ELEMENT_ARRAY_BUFFER`。束縛は、いま束縛している vertex array object に入る。
    ElementArray = 0x8893,
    /// `GL_COPY_READ_BUFFER`。用途からは選ばない。0 で埋めたバッファの中身を入れるときと、写しの元にするときに使う。
    CopyRead = 0x8F36,
    /// `GL_COPY_WRITE_BUFFER`。用途からは選ばない。同じ target のバッファどうしの写しの先にする。
    CopyWrite = 0x8F37,
    /// `GL_QUERY_BUFFER`。用途からは選ばない。query の結果を書かせる間だけ束縛する。
    Query = 0x9192,
    /// `GL_DRAW_INDIRECT_BUFFER`。用途の遷移の barrier の間だけ束縛する。
    DrawIndirect = 0x8F3F,
    /// `GL_DISPATCH_INDIRECT_BUFFER`。用途からは選ばない。間接の dispatch が数を読む間だけ束縛する。
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "indirect dispatch has no caller in product code")
    )]
    DispatchIndirect = 0x90EE,
    /// `GL_PIXEL_PACK_BUFFER`。扱いは `DrawIndirect` と同じ。
    PixelPack = 0x88EB,
    /// `GL_PIXEL_UNPACK_BUFFER`。扱いは `DrawIndirect` と同じ。
    PixelUnpack = 0x88EC,
}

/// `glBufferData` に渡す使い方の値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum DataUsage {
    /// `GL_STREAM_READ`。
    StreamRead = 0x88E1,
    /// `GL_DYNAMIC_DRAW`。
    DynamicDraw = 0x88E8,
}

/// 確保の方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Allocation {
    /// `glBufferStorage`。
    Storage {
        /// 渡す旗。
        flags: u32,
    },
    /// `glBufferData`。
    Data {
        /// 渡す使い方。
        usage: DataUsage,
    },
}

/// 確保 1 回の呼び方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Plan {
    /// 束縛する target。
    pub(super) target: Target,
    /// 確保の方式。
    pub(super) allocation: Allocation,
    /// 後で対応付けるときに `glMapBufferRange` へ渡す旗。確保のときに決まり、変わらない。対応付けない用途では 0。
    pub(super) map_flags: u32,
}

/// 拡張の名前の一覧が `glBufferStorage` を示しているか。一覧を読めなかったとき（`None`）は、持たないとする。
pub(super) fn storage_offered(extensions: Option<&[String]>) -> bool {
    extensions.is_some_and(|names| {
        names
            .iter()
            .any(|name| STORAGE_EXTENSIONS.contains(&name.as_str()))
    })
}

/// GL に渡せる大きさにする。`i32` に収まらなければ `None`。0 は見ない。
pub(super) fn gl_size(byte_len: u64) -> Option<i32> {
    i32::try_from(byte_len).ok()
}

/// 用途のバッファを束縛する target。
pub(super) fn target_of(usage: BufferUsage) -> Target {
    if usage.contains(BufferUsage::INDEX) {
        Target::ElementArray
    } else {
        Target::Array
    }
}

/// 用途から確保の呼び方を選ぶ。用途の値では断らない。
///
/// - `storage`: `glBufferStorage` を使えるか。
/// - `coherent`: 対応付けを coherent にするか。対応付けない用途では、旗を立てない。
/// - 戻り値: `glBufferStorage` を使えないのに `coherent` を求めたときは `None`。
pub(super) fn choose(usage: BufferUsage, storage: bool, coherent: bool) -> Option<Plan> {
    let read = usage.contains(BufferUsage::MAP_READ);
    let write = usage.contains(BufferUsage::MAP_WRITE);
    let when = |on: bool, bit: u32| if on { bit } else { 0 };

    let mut mapped = when(read, GL_MAP_READ_BIT) | when(write, GL_MAP_WRITE_BIT);
    let allocation = if storage {
        if read || write {
            mapped |= GL_MAP_PERSISTENT_BIT | when(coherent, GL_MAP_COHERENT_BIT);
        }
        let resolve = usage.contains(BufferUsage::QUERY_RESOLVE);
        Allocation::Storage {
            flags: mapped | when(resolve, GL_DYNAMIC_STORAGE_BIT),
        }
    } else if coherent {
        return None;
    } else if read {
        Allocation::Data {
            usage: DataUsage::StreamRead,
        }
    } else {
        Allocation::Data {
            usage: DataUsage::DynamicDraw,
        }
    };

    Some(Plan {
        target: target_of(usage),
        allocation,
        // `glBufferStorage` はこの旗を受けずにエラーにするので、対応付けの側だけに足す。
        map_flags: mapped | when(write && !coherent, GL_MAP_FLUSH_EXPLICIT_BIT),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ: BufferUsage = BufferUsage::MAP_READ;
    const WRITE: BufferUsage = BufferUsage::MAP_WRITE;
    const RESOLVE: BufferUsage = BufferUsage::QUERY_RESOLVE;

    /// 用途のビットの全部の組。
    fn all_usages() -> impl Iterator<Item = BufferUsage> {
        let bits = [
            BufferUsage::STORAGE,
            BufferUsage::UPLOAD,
            BufferUsage::DOWNLOAD,
            BufferUsage::VERTEX,
            BufferUsage::INDEX,
            BufferUsage::UNIFORM,
            BufferUsage::EXPORTABLE,
            BufferUsage::MAP_READ,
            BufferUsage::MAP_WRITE,
            BufferUsage::INDIRECT,
            BufferUsage::QUERY_RESOLVE,
            BufferUsage::BLAS_INPUT,
            BufferUsage::TLAS_INPUT,
            BufferUsage::EXPORTABLE_DMA_BUF,
        ];
        (0_u32..1 << bits.len()).map(move |set| {
            bits.iter()
                .enumerate()
                .filter(|(index, _)| set & (1 << index) != 0)
                .fold(BufferUsage::empty(), |all, (_, bit)| all | *bit)
        })
    }

    // GL-174
    #[test]
    fn only_an_index_usage_selects_the_element_array_target() {
        assert_eq!(Target::Array as u32, 0x8892);
        assert_eq!(Target::ElementArray as u32, 0x8893);
        for usage in all_usages() {
            let expected = if usage.contains(BufferUsage::INDEX) {
                Target::ElementArray
            } else {
                Target::Array
            };
            for storage in [true, false] {
                let plan = choose(usage, storage, false).unwrap();
                assert_eq!(plan.target, expected, "{usage:?}");
            }
        }
    }

    // GL-175
    #[test]
    fn storage_flags_follow_the_usage() {
        for (usage, coherent, expected) in [
            (BufferUsage::empty(), false, 0),
            (BufferUsage::STORAGE | BufferUsage::UPLOAD, false, 0),
            (BufferUsage::UNIFORM, true, 0),
            (READ, false, 0x0041),
            (READ, true, 0x00C1),
            (WRITE, false, 0x0042),
            (WRITE, true, 0x00C2),
            (READ | WRITE, false, 0x0043),
            (READ | WRITE, true, 0x00C3),
            (RESOLVE, false, 0x0100),
            (RESOLVE, true, 0x0100),
            (RESOLVE | READ, false, 0x0141),
        ] {
            let plan = choose(usage, true, coherent).unwrap();
            let expected = Allocation::Storage { flags: expected };
            assert_eq!(plan.allocation, expected, "{usage:?} {coherent}");
        }
    }

    // GL-175
    #[test]
    fn storage_flags_are_always_accepted_by_the_function() {
        for usage in all_usages() {
            for coherent in [false, true] {
                let plan = choose(usage, true, coherent).unwrap();
                let Allocation::Storage { flags } = plan.allocation else {
                    panic!("{usage:?} did not select the storage function");
                };
                // 使う旗は read・write・persistent・coherent・dynamic-storage の 5 つだけ。
                assert_eq!(flags & !0x01C3, 0, "{usage:?}");
                let mapped = flags & 0x0003 != 0;
                assert!(mapped || flags & 0x0040 == 0, "{usage:?}");
                assert!(flags & 0x0040 != 0 || flags & 0x0080 == 0, "{usage:?}");
            }
        }
    }

    // GL-176
    #[test]
    fn without_the_extension_the_usage_value_depends_on_map_read() {
        assert_eq!(DataUsage::StreamRead as u32, 0x88E1);
        assert_eq!(DataUsage::DynamicDraw as u32, 0x88E8);
        for usage in all_usages() {
            let expected = if usage.contains(READ) {
                DataUsage::StreamRead
            } else {
                DataUsage::DynamicDraw
            };
            let plan = choose(usage, false, false).unwrap();
            let expected = Allocation::Data { usage: expected };
            assert_eq!(plan.allocation, expected, "{usage:?}");
        }
    }

    // GL-330
    #[test]
    fn coherent_is_refused_without_the_extension() {
        for usage in all_usages() {
            assert_eq!(choose(usage, false, true), None, "{usage:?}");
            assert!(choose(usage, true, true).is_some(), "{usage:?}");
        }
    }

    // GL-188
    #[test]
    fn map_flags_follow_the_usage() {
        for (usage, storage, coherent, expected) in [
            (BufferUsage::STORAGE, true, true, 0),
            (BufferUsage::STORAGE, false, false, 0),
            (RESOLVE, true, false, 0),
            (READ, true, false, 0x0041),
            (READ, true, true, 0x00C1),
            (WRITE, true, false, 0x0052),
            (WRITE, true, true, 0x00C2),
            (READ | WRITE | RESOLVE, true, false, 0x0053),
            (READ, false, false, 0x0001),
            (WRITE, false, false, 0x0012),
            (READ | WRITE, false, false, 0x0013),
        ] {
            let plan = choose(usage, storage, coherent).unwrap();
            assert_eq!(plan.map_flags, expected, "{usage:?} {storage} {coherent}");
        }
    }

    // GL-177
    #[test]
    fn a_size_must_fit_in_i32() {
        for (byte_len, expected) in [
            (0, Some(0)),
            (1, Some(1)),
            (0x7FFF_FFFF, Some(i32::MAX)),
            (0x8000_0000, None),
            (0xFFFF_FFFF, None),
            (0x1_0000_0001, None),
            (u64::MAX, None),
        ] {
            assert_eq!(gl_size(byte_len), expected, "{byte_len}");
        }
    }

    // GL-175・GL-176
    #[test]
    fn either_extension_offers_the_storage_function() {
        let names = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();
        for (extensions, expected) in [
            (&["GL_ARB_buffer_storage"][..], true),
            (&["GL_A", "GL_EXT_buffer_storage"], true),
            (&["GL_ARB_buffer_storage_x", "gl_arb_buffer_storage"], false),
            (&[], false),
        ] {
            let extensions = names(extensions);
            assert_eq!(storage_offered(Some(&extensions)), expected);
        }
        assert!(!storage_offered(None));
    }
}
