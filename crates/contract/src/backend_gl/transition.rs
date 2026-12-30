//! バッファとテクスチャの用途と、用途の遷移に要る `glMemoryBarrier` の旗（TASK-2685 のポインタ）。
//!
//! GL が同期するのは、shader の storage への書き込みが後の操作から見えるようにすることだけ。遷移の元が storage への
//! 書き込みでなければ、何も送らない。どの用途の間にも GL の状態の切り替えは無い。GL は呼ばない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "resource transition rules have no caller in product code"
    )
)]

use std::ops::BitOr;

use fandhe_silicon_core::memory::BufferUsage;

use super::buffer::Target;

/// バッファの用途の集合。device の中の順序づけに使い、作成のときの用途（`BufferUsage`）とは別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct BufferUses(u16);

impl BufferUses {
    pub(super) const MAP_READ: Self = Self(1);
    pub(super) const MAP_WRITE: Self = Self(1 << 1);
    pub(super) const COPY_SRC: Self = Self(1 << 2);
    pub(super) const COPY_DST: Self = Self(1 << 3);
    pub(super) const INDEX: Self = Self(1 << 4);
    pub(super) const VERTEX: Self = Self(1 << 5);
    pub(super) const UNIFORM: Self = Self(1 << 6);
    pub(super) const STORAGE_READ_ONLY: Self = Self(1 << 7);
    pub(super) const STORAGE_READ_WRITE: Self = Self(1 << 8);
    pub(super) const INDIRECT: Self = Self(1 << 9);
    /// ほかの読み方の用途と同時に持てる用途。
    pub(super) const INCLUSIVE: Self = Self(
        Self::MAP_READ.0
            | Self::COPY_SRC.0
            | Self::INDEX.0
            | Self::VERTEX.0
            | Self::UNIFORM.0
            | Self::STORAGE_READ_ONLY.0
            | Self::INDIRECT.0,
    );

    /// `other` の用途を 1 つでも持つか。
    fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl BitOr for BufferUses {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// テクスチャの用途の集合。扱いは `BufferUses` と同じ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct TextureUses(u16);

impl TextureUses {
    pub(super) const COPY_SRC: Self = Self(1);
    pub(super) const COPY_DST: Self = Self(1 << 1);
    pub(super) const RESOURCE: Self = Self(1 << 2);
    pub(super) const COLOR_TARGET: Self = Self(1 << 3);
    pub(super) const DEPTH_STENCIL_READ: Self = Self(1 << 4);
    pub(super) const DEPTH_STENCIL_WRITE: Self = Self(1 << 5);
    pub(super) const STORAGE_READ_ONLY: Self = Self(1 << 6);
    pub(super) const STORAGE_WRITE_ONLY: Self = Self(1 << 7);
    pub(super) const STORAGE_READ_WRITE: Self = Self(1 << 8);
    /// ほかの読み方の用途と同時に持てる用途。
    pub(super) const INCLUSIVE: Self = Self(
        Self::COPY_SRC.0
            | Self::RESOURCE.0
            | Self::DEPTH_STENCIL_READ.0
            | Self::STORAGE_READ_ONLY.0,
    );

    /// `other` の用途を 1 つでも持つか。
    fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl BitOr for TextureUses {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// 間に barrier を置かない、バッファの用途。
pub(super) fn ordered_buffer_usages() -> BufferUses {
    BufferUses::INCLUSIVE | BufferUses::MAP_WRITE
}

/// 間に barrier を置かない、テクスチャの用途。
pub(super) fn ordered_texture_usages() -> TextureUses {
    TextureUses::INCLUSIVE | TextureUses::COLOR_TARGET | TextureUses::DEPTH_STENCIL_WRITE
}

/// `GL_VERTEX_ATTRIB_ARRAY_BARRIER_BIT`。
const VERTEX_ATTRIB_ARRAY: u32 = 0x0001;
/// `GL_ELEMENT_ARRAY_BARRIER_BIT`。
const ELEMENT_ARRAY: u32 = 0x0002;
/// `GL_UNIFORM_BARRIER_BIT`。
const UNIFORM: u32 = 0x0004;
/// `GL_TEXTURE_FETCH_BARRIER_BIT`。
const TEXTURE_FETCH: u32 = 0x0008;
/// `GL_SHADER_IMAGE_ACCESS_BARRIER_BIT`。
const SHADER_IMAGE_ACCESS: u32 = 0x0020;
/// `GL_COMMAND_BARRIER_BIT`。
const COMMAND: u32 = 0x0040;
/// `GL_PIXEL_BUFFER_BARRIER_BIT`。
const PIXEL_BUFFER: u32 = 0x0080;
/// `GL_TEXTURE_UPDATE_BARRIER_BIT`。
const TEXTURE_UPDATE: u32 = 0x0100;
/// `GL_BUFFER_UPDATE_BARRIER_BIT`。
const BUFFER_UPDATE: u32 = 0x0200;
/// `GL_FRAMEBUFFER_BARRIER_BIT`。
const FRAMEBUFFER: u32 = 0x0400;
/// `GL_SHADER_STORAGE_BARRIER_BIT`。
const SHADER_STORAGE: u32 = 0x2000;

/// バッファの遷移の先の用途 1 つ分の、旗と、barrier の間だけ束縛する target。
type BufferRow = (BufferUses, u32, Option<Target>);

// コピーの旗は、画素の転送のほかに `glCopyBufferSubData`・`glBufferSubData` に効く。
const BUFFER_ROWS: [BufferRow; 10] = [
    (BufferUses::VERTEX, VERTEX_ATTRIB_ARRAY, Some(Target::Array)),
    (BufferUses::INDEX, ELEMENT_ARRAY, Some(Target::ElementArray)),
    (BufferUses::UNIFORM, UNIFORM, None),
    (BufferUses::INDIRECT, COMMAND, Some(Target::DrawIndirect)),
    (
        BufferUses::COPY_SRC,
        PIXEL_BUFFER | BUFFER_UPDATE,
        Some(Target::PixelUnpack),
    ),
    (
        BufferUses::COPY_DST,
        PIXEL_BUFFER | BUFFER_UPDATE,
        Some(Target::PixelPack),
    ),
    (BufferUses::MAP_READ, BUFFER_UPDATE, None),
    (BufferUses::MAP_WRITE, BUFFER_UPDATE, None),
    (BufferUses::STORAGE_READ_ONLY, SHADER_STORAGE, None),
    (BufferUses::STORAGE_READ_WRITE, SHADER_STORAGE, None),
];

const TEXTURE_ROWS: [(TextureUses, u32); 9] = [
    (TextureUses::RESOURCE, TEXTURE_FETCH),
    (TextureUses::STORAGE_READ_ONLY, SHADER_IMAGE_ACCESS),
    (TextureUses::STORAGE_WRITE_ONLY, SHADER_IMAGE_ACCESS),
    (TextureUses::STORAGE_READ_WRITE, SHADER_IMAGE_ACCESS),
    // 画素の pack、framebuffer を通す読み、`glGetTexImage` に効く。
    (
        TextureUses::COPY_SRC,
        PIXEL_BUFFER | FRAMEBUFFER | TEXTURE_UPDATE,
    ),
    (TextureUses::COPY_DST, TEXTURE_UPDATE),
    (TextureUses::COLOR_TARGET, FRAMEBUFFER),
    (TextureUses::DEPTH_STENCIL_READ, FRAMEBUFFER),
    (TextureUses::DEPTH_STENCIL_WRITE, FRAMEBUFFER),
];

/// 申告した用途に対応する `BufferUses` の和。`COPY_DST` は、申告に依らず含む。
pub(super) fn declared_buffer_uses(usage: BufferUsage) -> BufferUses {
    [
        (BufferUsage::STORAGE, BufferUses::STORAGE_READ_WRITE),
        (BufferUsage::UPLOAD, BufferUses::COPY_DST),
        (BufferUsage::DOWNLOAD, BufferUses::COPY_SRC),
        (BufferUsage::MAP_READ, BufferUses::MAP_READ),
        (BufferUsage::MAP_WRITE, BufferUses::MAP_WRITE),
        (BufferUsage::INDIRECT, BufferUses::INDIRECT),
        (BufferUsage::VERTEX, BufferUses::VERTEX),
        (BufferUsage::INDEX, BufferUses::INDEX),
        (BufferUsage::UNIFORM, BufferUses::UNIFORM),
    ]
    .into_iter()
    .filter(|(declared, _)| usage.contains(*declared))
    .fold(BufferUses::COPY_DST, |all, (_, used)| all | used)
}

/// バッファを `to` の用途で使う前に送る旗。
pub(super) fn buffer_barrier_bits(to: BufferUses) -> u32 {
    BUFFER_ROWS
        .iter()
        .filter(|(used, ..)| to.intersects(*used))
        .fold(0, |bits, (_, bit, _)| bits | bit)
}

/// バッファを `to` の用途で使う前に、barrier の間だけバッファを束縛する target。
pub(super) fn buffer_barrier_targets(to: BufferUses) -> impl Iterator<Item = Target> {
    BUFFER_ROWS
        .iter()
        .filter(move |(used, ..)| to.intersects(*used))
        .filter_map(|(.., target)| *target)
}

/// バッファの遷移で barrier が要るか。元が storage への書き込みで、先の用途に旗があるときだけ要る。
pub(super) fn buffer_needs_barrier(from: BufferUses, to: BufferUses) -> bool {
    from.intersects(BufferUses::STORAGE_READ_WRITE) && buffer_barrier_bits(to) != 0
}

/// テクスチャの遷移の並びにまとめて送る旗。組は遷移の元と先。0 は、何も送らない。
///
/// 元が storage への書き込みの遷移だけを数え、その先の用途の旗を 1 つにまとめる。
pub(super) fn texture_barrier_bits(
    transitions: impl IntoIterator<Item = (TextureUses, TextureUses)>,
) -> u32 {
    let written = TextureUses::STORAGE_WRITE_ONLY | TextureUses::STORAGE_READ_WRITE;
    let to = transitions
        .into_iter()
        .filter(|(from, _)| from.intersects(written))
        .fold(TextureUses::default(), |all, (_, to)| all | to);
    TEXTURE_ROWS
        .iter()
        .filter(|(used, _)| to.intersects(*used))
        .fold(0, |bits, (_, bit)| bits | bit)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_BUFFER: [BufferUses; 10] = [
        BufferUses::MAP_READ,
        BufferUses::MAP_WRITE,
        BufferUses::COPY_SRC,
        BufferUses::COPY_DST,
        BufferUses::INDEX,
        BufferUses::VERTEX,
        BufferUses::UNIFORM,
        BufferUses::STORAGE_READ_ONLY,
        BufferUses::STORAGE_READ_WRITE,
        BufferUses::INDIRECT,
    ];
    const ALL_TEXTURE: [TextureUses; 9] = [
        TextureUses::COPY_SRC,
        TextureUses::COPY_DST,
        TextureUses::RESOURCE,
        TextureUses::COLOR_TARGET,
        TextureUses::DEPTH_STENCIL_READ,
        TextureUses::DEPTH_STENCIL_WRITE,
        TextureUses::STORAGE_READ_ONLY,
        TextureUses::STORAGE_WRITE_ONLY,
        TextureUses::STORAGE_READ_WRITE,
    ];

    // GL-189
    #[test]
    fn the_ordered_buffer_usages_are_the_inclusive_ones_and_map_write() {
        let ordered = ordered_buffer_usages();
        let outside: Vec<BufferUses> = ALL_BUFFER
            .into_iter()
            .filter(|used| !ordered.intersects(*used))
            .collect();
        assert_eq!(
            outside,
            [BufferUses::COPY_DST, BufferUses::STORAGE_READ_WRITE]
        );
    }

    // GL-211
    #[test]
    fn the_ordered_texture_usages_are_the_inclusive_ones_and_the_two_attachment_writes() {
        let ordered = ordered_texture_usages();
        let outside: Vec<TextureUses> = ALL_TEXTURE
            .into_iter()
            .filter(|used| !ordered.intersects(*used))
            .collect();
        let expected = [
            TextureUses::COPY_DST,
            TextureUses::STORAGE_WRITE_ONLY,
            TextureUses::STORAGE_READ_WRITE,
        ];
        assert_eq!(outside, expected);
    }

    // GL-277
    #[test]
    fn only_a_transition_from_a_storage_write_needs_a_barrier() {
        for from in ALL_BUFFER {
            assert_eq!(
                buffer_needs_barrier(from, BufferUses::UNIFORM),
                from == BufferUses::STORAGE_READ_WRITE,
                "{from:?}"
            );
        }
        for from in ALL_TEXTURE {
            let writes = [
                TextureUses::STORAGE_WRITE_ONLY,
                TextureUses::STORAGE_READ_WRITE,
            ];
            let bits = texture_barrier_bits([(from, TextureUses::RESOURCE)]);
            assert_eq!(bits != 0, writes.contains(&from), "{from:?}");
        }
        let none = BufferUses::default();
        assert!(!buffer_needs_barrier(BufferUses::STORAGE_READ_WRITE, none));
        assert_eq!(texture_barrier_bits([]), 0);
    }

    // GL-278
    #[test]
    fn each_buffer_usage_has_its_bit_and_target() {
        let expected: [(u32, Option<u32>); 10] = [
            (0x0200, None),
            (0x0200, None),
            (0x0280, Some(0x88EC)),
            (0x0280, Some(0x88EB)),
            (0x0002, Some(0x8893)),
            (0x0001, Some(0x8892)),
            (0x0004, None),
            (0x2000, None),
            (0x2000, None),
            (0x0040, Some(0x8F3F)),
        ];
        for (to, (bits, target)) in ALL_BUFFER.into_iter().zip(expected) {
            assert_eq!(buffer_barrier_bits(to), bits, "{to:?}");
            let targets: Vec<u32> = buffer_barrier_targets(to).map(|t| t as u32).collect();
            assert_eq!(targets, Vec::from_iter(target), "{to:?}");
        }
    }

    #[test]
    fn declared_usages_become_the_bits_of_every_later_use() {
        let bits = |usage| buffer_barrier_bits(declared_buffer_uses(usage));
        // 申告が無くても、`COPY_DST` の旗が入る。
        assert_eq!(bits(BufferUsage::empty()), 0x0280);
        assert_eq!(bits(BufferUsage::STORAGE), 0x2280);
        // `QUERY_RESOLVE` は旗を足さない。
        assert_eq!(
            bits(BufferUsage::STORAGE | BufferUsage::QUERY_RESOLVE),
            0x2280
        );
        for (usage, used) in [
            (BufferUsage::UPLOAD, BufferUses::COPY_DST),
            (BufferUsage::DOWNLOAD, BufferUses::COPY_SRC),
            (BufferUsage::MAP_READ, BufferUses::MAP_READ),
            (BufferUsage::MAP_WRITE, BufferUses::MAP_WRITE),
            (BufferUsage::INDIRECT, BufferUses::INDIRECT),
            (BufferUsage::VERTEX, BufferUses::VERTEX),
            (BufferUsage::INDEX, BufferUses::INDEX),
            (BufferUsage::UNIFORM, BufferUses::UNIFORM),
        ] {
            assert_eq!(
                declared_buffer_uses(usage),
                BufferUses::COPY_DST | used,
                "{usage:?}"
            );
        }
    }

    // GL-279
    #[test]
    fn each_texture_usage_has_its_bit() {
        let expected = [
            0x0580, 0x0100, 0x0008, 0x0400, 0x0400, 0x0400, 0x0020, 0x0020, 0x0020,
        ];
        for (to, bits) in ALL_TEXTURE.into_iter().zip(expected) {
            let from = TextureUses::STORAGE_READ_WRITE;
            assert_eq!(texture_barrier_bits([(from, to)]), bits, "{to:?}");
        }
    }
}
