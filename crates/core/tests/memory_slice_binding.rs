//! 範囲・全体を束縛の値へ写す口を、外の crate から公開のパスで確かめる統合テスト
//! （TASK-311 の 6/6）。
//!
//! 元のハンドル・開始位置・大きさが落ちないこと、長さ 0 を拒むこと、写した値を束縛の組と
//! 既存の検査の関数へ渡したときの結果を確かめる。拒否の文言の字句は固定しない。

use core::num::NonZeroU64;

use fandhe_silicon_core::binding::{
    BindGroup, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration,
    BindingResource, BindingType, BufferBinding, BufferBindingType, ShaderStageSet,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    DType, OperandBinding, OperandSpec, validate_dispatch_operands,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, validate_buffer_range};

fn handle(len: u64) -> BufferHandle {
    BufferHandle::__backend_new(0, 1, 1, len, BufferUsage::STORAGE)
}

fn is_invalid<T>(r: &Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

/// 元のハンドル・開始位置・大きさの 3 つが期待どおりか。`size` は `None` でないことも見る。
fn assert_binding(b: &BufferBinding<'_>, h: &BufferHandle, offset: u64, size: u64) {
    assert!(core::ptr::eq(b.buffer, h));
    assert_eq!(b.offset, offset);
    assert_eq!(b.size.map(NonZeroU64::get), Some(size));
}

fn unwrap_buffer<'a>(r: &BindingResource<'a>) -> BufferBinding<'a> {
    match r {
        BindingResource::Buffer(b) => b.clone(),
        _ => panic!("unexpected variant"),
    }
}

#[test]
fn slice_binding_keeps_buffer_offset_and_size() {
    // MEM-39
    let h = handle(16);
    // 末尾の手前で終わる範囲と、末尾ちょうどの範囲のどちらも大きさを持つ。
    for (o, s) in [(0u64, 1u64), (4, 8), (8, 8), (15, 1), (0, 16)] {
        let b = h.slice(o, s).expect("in range").to_buffer_binding();
        assert_binding(&b.expect("bindable"), &h, o, s);
    }
}

#[test]
fn slice_binding_accepts_u64_max_length() {
    let h = handle(u64::MAX);
    for (o, s) in [(0, u64::MAX), (u64::MAX - 1, 1)] {
        let b = h.slice(o, s).expect("in range").to_buffer_binding();
        assert_binding(&b.expect("bindable"), &h, o, s);
    }
}

#[test]
fn alignment_and_usage_are_not_checked() {
    let h = BufferHandle::__backend_new(0, 1, 1, 16, BufferUsage::UPLOAD);
    let b = h.slice(3, 5).expect("in range").to_buffer_binding();
    assert_binding(&b.expect("bindable"), &h, 3, 5);
    assert!(h.as_entire_binding().is_ok());
}

#[test]
fn nested_slice_binding_offset_is_from_buffer_start() {
    let h = handle(32);
    let a = h.slice(3, 24).expect("in range");
    let b = a.slice(5, 16).expect("in range");
    let c = b.slice(1, 10).expect("in range");
    for (sl, o, s) in [(a, 3, 24), (b, 8, 16), (c, 9, 10)] {
        assert_binding(&sl.to_buffer_binding().expect("bindable"), &h, o, s);
    }
}

#[test]
fn zero_length_slice_is_rejected() {
    let h = handle(16);
    // 先頭・途中・末尾と、入れ子で作った長さ 0。途中の範囲は末尾までの束縛に広がらない。
    for o in [0u64, 4, 16] {
        let sl = h.slice(o, 0).expect("in range");
        assert!(is_invalid(&sl.to_buffer_binding()), "offset {o}");
    }
    let nested = h.slice(4, 8).expect("in range").slice(8, 0);
    assert!(is_invalid(&nested.expect("in range").to_buffer_binding()));
}

#[test]
fn entire_buffer_binding_matches_entire_slice() {
    // MEM-39
    for len in [1u64, 16, u64::MAX] {
        let h = handle(len);
        assert_binding(&h.as_entire_buffer_binding().expect("bindable"), &h, 0, len);
        let via_slice = h.as_entire_slice().to_buffer_binding();
        assert_binding(&via_slice.expect("bindable"), &h, 0, len);
    }
}

#[test]
fn entire_binding_wraps_entire_buffer_binding() {
    // MEM-38
    for len in [1u64, 16, u64::MAX] {
        let h = handle(len);
        let r = h.as_entire_binding().expect("bindable");
        assert_binding(&unwrap_buffer(&r), &h, 0, len);
    }
}

#[test]
fn empty_buffer_is_rejected_by_entire_bindings() {
    let h = handle(0);
    assert!(is_invalid(&h.as_entire_buffer_binding()));
    assert!(is_invalid(&h.as_entire_binding()));
    assert!(is_invalid(&h.as_entire_slice().to_buffer_binding()));
}

#[test]
fn binding_outlives_the_slice_value() {
    let h = handle(16);
    let b = {
        let sl = h.slice(4, 8).expect("in range");
        sl.to_buffer_binding().expect("bindable")
    };
    assert_binding(&b, &h, 4, 8);
}

#[test]
fn converting_twice_gives_the_same_result() {
    let h = handle(16);
    let sl = h.slice(4, 8).expect("in range");
    let empty = h.slice(4, 0).expect("in range");
    for _ in 0..2 {
        assert_binding(&sl.to_buffer_binding().expect("bindable"), &h, 4, 8);
        assert_eq!(
            empty.to_buffer_binding().err(),
            h.slice(4, 0).expect("in range").to_buffer_binding().err()
        );
    }
    // 写した後も範囲の値は変わらない。
    assert_eq!((sl.offset(), sl.size()), (4, 8));
}

#[test]
fn bindings_pass_through_bind_group_unchanged() {
    let decl = |binding| {
        BindingDeclaration::new(
            binding,
            ShaderStageSet::COMPUTE,
            BindingType::buffer(BufferBindingType::Storage { read_only: false }),
        )
    };
    let decls = [decl(0), decl(1)];
    let layout = BindGroupLayout::__backend_new(1, &BindGroupLayoutDescriptor::new(&decls));
    let h = handle(16);
    let part = h.slice(4, 8).expect("in range").to_buffer_binding();
    let entries = [
        BindGroupEntry::new(0, BindingResource::Buffer(part.expect("bindable"))),
        BindGroupEntry::new(1, h.as_entire_binding().expect("bindable")),
    ];
    let group = BindGroup::__backend_new(1, &layout, &entries);
    let got = group.entries();
    assert_eq!(got.len(), group.layout().entries().len());
    for (entry, (decl, (o, s))) in got.iter().zip(decls.iter().zip([(4, 8), (0, 16)])) {
        assert_eq!(entry.binding, decl.binding);
        assert_binding(&unwrap_buffer(&entry.resource), &h, o, s);
    }
}

#[test]
fn bound_range_agrees_with_existing_checks() {
    let h = handle(32);
    let b = h.slice(8, 16).expect("in range").to_buffer_binding();
    let b = b.expect("bindable");
    let size = b.size.expect("size is kept").get();
    assert_eq!(validate_buffer_range(b.offset, size, h.size()), Ok(()));

    // 束縛の終端を容量として宣言と照らす。範囲の大きさちょうどは通り、1 要素の超過は、
    // 元のバッファの残りに収まっていても拒まれる。
    let end = b.offset.checked_add(size).expect("no overflow");
    let binding = OperandBinding {
        slot: 0,
        offset: b.offset,
    };
    let check = |elements: u64, alignment: u32| {
        let shape = [elements];
        let spec = OperandSpec {
            slot: 0,
            dtype: DType::F32,
            shape: &shape,
            stride: &[1],
            alignment,
        };
        validate_dispatch_operands(&[spec], &[binding], &[], |_| Some(end), h.size())
    };
    assert_eq!(check(4, 8), Ok(()));
    assert!(is_invalid(&check(5, 8)));
    // 開始位置 8 は 16 の倍数でない。
    assert!(is_invalid(&check(4, 16)));
}
