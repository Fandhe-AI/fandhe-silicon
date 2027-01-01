//! SPIR-V の宣言を（set, binding）ごとに取り出す関数を、別 crate から公開の入口だけで確かめる統合テスト（spec TASK-513）。
//!
//! 走るのは feature `backend-vulkan` と `test-support` の両方が有効な組だけ（`Cargo.toml` の `required-features`）。
//! 入力はこのファイルの中で語の列として組み立てる。バイナリのファイル・外部の道具・GPU には依らない。
//! 命令・装飾・storage class の番号は Khronos の公開の SPIR-V 仕様のものを、このファイルの定数として持つ。
//! 置き場の説明は `docs/vulkan-operand-extraction.md`。
//! spec との対応は `docs/spec/05-tasks.md` の TASK-513 のポインタのみ。

#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::spirv_operands::{
    BindingOperand, ByteLength, ExtractedOperand, ScalarKind, SpirvExtractError, UnsupportedShape,
    extract_storage_buffer_bindings, extract_storage_buffer_bindings_for_entry,
    extract_storage_buffer_operands,
};

const MAGIC: u32 = 0x0723_0203;
const HEADER_WORDS: usize = 5;

const OP_TYPE_BOOL: u16 = 20;
const OP_TYPE_INT: u16 = 21;
const OP_TYPE_FLOAT: u16 = 22;
const OP_TYPE_VECTOR: u16 = 23;
const OP_TYPE_MATRIX: u16 = 24;
const OP_TYPE_ARRAY: u16 = 28;
const OP_TYPE_RUNTIME_ARRAY: u16 = 29;
const OP_TYPE_STRUCT: u16 = 30;
const OP_TYPE_POINTER: u16 = 32;
const OP_CONSTANT: u16 = 43;
const OP_VARIABLE: u16 = 59;
const OP_DECORATE: u16 = 71;
const OP_MEMBER_DECORATE: u16 = 72;
const OP_DECORATION_GROUP: u16 = 73;

const DECO_BLOCK: u32 = 2;
const DECO_BUFFER_BLOCK: u32 = 3;
const DECO_ARRAY_STRIDE: u32 = 6;
const DECO_BINDING: u32 = 33;
const DECO_DESCRIPTOR_SET: u32 = 34;
const DECO_OFFSET: u32 = 35;

const SC_UNIFORM: u32 = 2;
const SC_PRIVATE: u32 = 6;
const SC_PUSH_CONSTANT: u32 = 9;
const SC_STORAGE_BUFFER: u32 = 12;

type Inst = Vec<u32>;

/// 命令 1 つを語の列にする（語数は自動で入れる）。
fn inst(opcode: u16, ops: &[u32]) -> Inst {
    let mut v = vec![((ops.len() as u32 + 1) << 16) | u32::from(opcode)];
    v.extend_from_slice(ops);
    v
}

fn opcode_of(i: &Inst) -> u16 {
    (i[0] & 0xFFFF) as u16
}

fn module(insts: &[Inst]) -> Vec<u32> {
    let mut w = vec![MAGIC, 0x0001_0000, 0, 1000, 0];
    for i in insts {
        w.extend_from_slice(i);
    }
    w
}

/// 命令の列から、opcode と先頭のオペランドが合うものを取り除く。
fn remove(insts: &mut Vec<Inst>, opcode: u16, ops_prefix: &[u32]) {
    let before = insts.len();
    insts.retain(|i| !(opcode_of(i) == opcode && i[1..].starts_with(ops_prefix)));
    assert!(insts.len() < before, "removal target not found");
}

/// 命令の列のうち、opcode と先頭のオペランドが合うものを差し替える。
fn replace(insts: &mut [Inst], opcode: u16, ops_prefix: &[u32], new: Inst) {
    let slot = insts
        .iter_mut()
        .find(|i| opcode_of(i) == opcode && i[1..].starts_with(ops_prefix))
        .expect("replacement target not found");
    *slot = new;
}

/// 要素の型。
#[derive(Clone, Copy)]
enum Elem {
    Float(u32),
    Int(u32, bool),
}

/// 配列の長さの指定。
#[derive(Clone, Copy)]
enum Len {
    Runtime,
    Fixed { value: u32, signed: bool },
}

/// buffer 1 つの指定。引数を増やさないための束ね。
#[derive(Clone, Copy)]
struct Buf {
    elem: Elem,
    len: Len,
    stride: Option<u32>,
    set: u32,
    binding: u32,
    /// id の起点。複数の buffer を 1 つのモジュールに入れるときは重ならない値にする。
    base: u32,
}

impl Buf {
    /// f32 の runtime array（stride 4）、set 0・binding 0。
    fn f32_runtime() -> Self {
        Buf {
            elem: Elem::Float(32),
            len: Len::Runtime,
            stride: Some(4),
            set: 0,
            binding: 0,
            base: 0,
        }
    }

    /// f32 の固定長（符号なし 32 ビットの長さ）、stride 4。
    fn f32_fixed(len: u32) -> Self {
        Buf {
            len: Len::Fixed {
                value: len,
                signed: false,
            },
            ..Self::f32_runtime()
        }
    }

    fn at(self, set: u32, binding: u32, base: u32) -> Self {
        Buf {
            set,
            binding,
            base,
            ..self
        }
    }

    // id の割り当て: +1 要素の型、+2 配列の型、+3 struct、+4 pointer、+5 変数、+6 長さの整数型、+7 長さの定数。
    fn elem_id(&self) -> u32 {
        self.base + 1
    }
    fn array_id(&self) -> u32 {
        self.base + 2
    }
    fn struct_id(&self) -> u32 {
        self.base + 3
    }
    fn ptr_id(&self) -> u32 {
        self.base + 4
    }
    fn var_id(&self) -> u32 {
        self.base + 5
    }
    fn len_ty_id(&self) -> u32 {
        self.base + 6
    }
    fn len_id(&self) -> u32 {
        self.base + 7
    }

    /// 道具が読む形の storage buffer 1 つ分の命令（装飾 → 型 → 定数 → 変数の順）。
    fn insts(&self) -> Vec<Inst> {
        let mut v = vec![
            inst(OP_DECORATE, &[self.struct_id(), DECO_BLOCK]),
            inst(OP_MEMBER_DECORATE, &[self.struct_id(), 0, DECO_OFFSET, 0]),
            inst(OP_DECORATE, &[self.var_id(), DECO_DESCRIPTOR_SET, self.set]),
            inst(OP_DECORATE, &[self.var_id(), DECO_BINDING, self.binding]),
        ];
        if let Some(stride) = self.stride {
            v.push(inst(
                OP_DECORATE,
                &[self.array_id(), DECO_ARRAY_STRIDE, stride],
            ));
        }
        v.push(match self.elem {
            Elem::Float(bits) => inst(OP_TYPE_FLOAT, &[self.elem_id(), bits]),
            Elem::Int(bits, signed) => {
                inst(OP_TYPE_INT, &[self.elem_id(), bits, u32::from(signed)])
            }
        });
        match self.len {
            Len::Runtime => v.push(inst(
                OP_TYPE_RUNTIME_ARRAY,
                &[self.array_id(), self.elem_id()],
            )),
            Len::Fixed { value, signed } => {
                v.push(inst(
                    OP_TYPE_INT,
                    &[self.len_ty_id(), 32, u32::from(signed)],
                ));
                v.push(inst(OP_CONSTANT, &[self.len_ty_id(), self.len_id(), value]));
                v.push(inst(
                    OP_TYPE_ARRAY,
                    &[self.array_id(), self.elem_id(), self.len_id()],
                ));
            }
        }
        v.push(inst(OP_TYPE_STRUCT, &[self.struct_id(), self.array_id()]));
        v.push(inst(
            OP_TYPE_POINTER,
            &[self.ptr_id(), SC_STORAGE_BUFFER, self.struct_id()],
        ));
        v.push(inst(
            OP_VARIABLE,
            &[self.ptr_id(), self.var_id(), SC_STORAGE_BUFFER],
        ));
        v
    }
}

type Old = Result<Vec<ExtractedOperand>, SpirvExtractError>;
type New = Result<Vec<BindingOperand>, SpirvExtractError>;

fn old(w: &[u32]) -> Old {
    extract_storage_buffer_operands(w)
}

fn new(w: &[u32]) -> New {
    extract_storage_buffer_bindings(w)
}

fn as_known(r: Old) -> New {
    r.map(|v| v.into_iter().map(BindingOperand::Known).collect())
}

fn unsupported(id: u32, shape: UnsupportedShape) -> SpirvExtractError {
    SpirvExtractError::Unsupported { id, shape }
}

fn flat(bufs: &[Buf]) -> Vec<Inst> {
    bufs.iter().flat_map(Buf::insts).collect()
}

/// 要素の型の命令を差し替えた buffer の命令（要素が Bool・vector・matrix・struct）。
fn odd_element(buf: Buf, kind: u16) -> Vec<Inst> {
    let mut v = buf.insts();
    let e = buf.elem_id();
    let comp = buf.base + 8;
    let new_inst = match kind {
        OP_TYPE_BOOL => inst(OP_TYPE_BOOL, &[e]),
        OP_TYPE_STRUCT => inst(OP_TYPE_STRUCT, &[e, comp]),
        _ => inst(kind, &[e, comp, 4]),
    };
    replace(&mut v, OP_TYPE_FLOAT, &[e], new_inst);
    v.push(inst(OP_TYPE_FLOAT, &[comp, 32]));
    v
}

/// runtime array の要素が struct になる（block の配列）buffer。
fn block_array(buf: Buf) -> Vec<Inst> {
    let mut v = buf.insts();
    replace(
        &mut v,
        OP_TYPE_RUNTIME_ARRAY,
        &[buf.array_id()],
        inst(OP_TYPE_RUNTIME_ARRAY, &[buf.array_id(), buf.struct_id()]),
    );
    replace(
        &mut v,
        OP_TYPE_POINTER,
        &[buf.ptr_id()],
        inst(
            OP_TYPE_POINTER,
            &[buf.ptr_id(), SC_STORAGE_BUFFER, buf.array_id()],
        ),
    );
    v
}

fn known_f32(set: u32, binding: u32) -> BindingOperand {
    BindingOperand::Known(ExtractedOperand {
        set,
        binding,
        element: ScalarKind::Float { bits: 32 },
        element_bytes: 4,
        array_stride: Some(4),
        byte_length: ByteLength::Unsized,
    })
}

// ART-59
#[test]
fn bindings_of_a_supported_module_equal_the_old_function_as_known() {
    let mut with_push = flat(&[Buf::f32_runtime().at(0, 0, 10)]);
    with_push.push(inst(OP_TYPE_POINTER, &[80, SC_PUSH_CONSTANT, 81]));
    with_push.push(inst(OP_VARIABLE, &[80, 82, SC_PUSH_CONSTANT]));
    let cases: Vec<Vec<Inst>> = vec![
        flat(&[
            Buf::f32_runtime().at(0, 0, 10),
            Buf::f32_runtime().at(0, 1, 20),
            Buf::f32_runtime().at(0, 2, 30),
        ]),
        flat(&[
            Buf::f32_runtime().at(0, 0, 10),
            Buf::f32_runtime().at(0, 1, 20),
            Buf {
                elem: Elem::Int(32, true),
                ..Buf::f32_fixed(8)
            }
            .at(0, 2, 30),
        ]),
        flat(&[Buf::f32_fixed(3).at(1, 7, 10)]),
        with_push,
        vec![],
    ];
    for insts in cases {
        let w = module(&insts);
        let got = new(&w);
        assert!(got.is_ok());
        assert_eq!(got, as_known(old(&w)));
    }
    assert_eq!(new(&module(&[])), Ok(vec![]));
}

#[test]
fn unsupported_bool_vector_matrix_and_struct_elements_become_unknown_per_binding() {
    let mut insts = flat(&[Buf::f32_runtime().at(0, 0, 10)]);
    insts.extend(odd_element(Buf::f32_runtime().at(0, 1, 20), OP_TYPE_BOOL));
    insts.extend(odd_element(Buf::f32_runtime().at(0, 2, 30), OP_TYPE_VECTOR));
    insts.extend(odd_element(Buf::f32_runtime().at(0, 3, 40), OP_TYPE_MATRIX));
    insts.extend(odd_element(Buf::f32_runtime().at(0, 4, 50), OP_TYPE_STRUCT));
    let w = module(&insts);
    let shapes = [
        UnsupportedShape::Bool,
        UnsupportedShape::VectorOrMatrix,
        UnsupportedShape::VectorOrMatrix,
        UnsupportedShape::StructElement,
    ];
    let mut expected = vec![known_f32(0, 0)];
    for (k, shape) in shapes.iter().enumerate() {
        expected.push(BindingOperand::Unknown {
            set: 0,
            binding: k as u32 + 1,
            shape: *shape,
        });
    }
    let got = new(&w).unwrap();
    assert_eq!(got, expected);
    for (k, b) in got.iter().enumerate() {
        assert_eq!(b.key(), (0, k as u32));
    }
    // 既存の関数は宣言の順で最初の不明の変数（id 25）で失敗する。
    assert_eq!(old(&w), Err(unsupported(25, UnsupportedShape::Bool)));
}

#[test]
fn other_unsupported_shapes_and_malformed_input_still_fail_the_whole_module() {
    let b = Buf::f32_runtime();
    let mut cases: Vec<(Vec<Inst>, SpirvExtractError)> = Vec::new();

    cases.push((block_array(b), unsupported(5, UnsupportedShape::BlockArray)));

    let mut v = b.insts();
    replace(
        &mut v,
        OP_TYPE_POINTER,
        &[4],
        inst(OP_TYPE_POINTER, &[4, SC_UNIFORM, 3]),
    );
    replace(
        &mut v,
        OP_VARIABLE,
        &[4, 5],
        inst(OP_VARIABLE, &[4, 5, SC_UNIFORM]),
    );
    v.push(inst(OP_DECORATE, &[3, DECO_BUFFER_BLOCK]));
    cases.push((v, unsupported(5, UnsupportedShape::LegacyBufferBlock)));

    let mut v = b.insts();
    remove(&mut v, OP_MEMBER_DECORATE, &[3]);
    cases.push((v, unsupported(5, UnsupportedShape::MissingMemberOffset)));

    let mut v = b.insts();
    replace(
        &mut v,
        OP_MEMBER_DECORATE,
        &[3],
        inst(OP_MEMBER_DECORATE, &[3, 0, DECO_OFFSET, 4]),
    );
    cases.push((v, unsupported(5, UnsupportedShape::NonZeroMemberOffset)));

    let mut v = b.insts();
    remove(&mut v, OP_DECORATE, &[3, DECO_BLOCK]);
    cases.push((v, unsupported(5, UnsupportedShape::BlockShape)));

    let mut v = b.insts();
    v.push(inst(OP_DECORATION_GROUP, &[99]));
    cases.push((v, unsupported(99, UnsupportedShape::DecorationGroup)));

    let mut v = b.insts();
    replace(&mut v, OP_TYPE_FLOAT, &[1], inst(OP_TYPE_FLOAT, &[1, 12]));
    cases.push((v, unsupported(5, UnsupportedShape::BitWidth)));

    let zero_stride = Buf {
        stride: Some(0),
        ..b
    };
    cases.push((
        zero_stride.insts(),
        unsupported(5, UnsupportedShape::ZeroStride),
    ));

    let no_stride = Buf {
        stride: None,
        ..Buf::f32_fixed(4)
    };
    cases.push((
        no_stride.insts(),
        unsupported(5, UnsupportedShape::MissingArrayStride),
    ));

    cases.push((
        Buf::f32_fixed(0).insts(),
        unsupported(5, UnsupportedShape::InvalidLength),
    ));

    let mut v = b.insts();
    replace(
        &mut v,
        OP_TYPE_FLOAT,
        &[1],
        inst(OP_TYPE_POINTER, &[1, SC_PRIVATE, 3]),
    );
    cases.push((v, unsupported(5, UnsupportedShape::OtherType)));

    let mut v = b.insts();
    remove(&mut v, OP_DECORATE, &[5, DECO_DESCRIPTOR_SET]);
    cases.push((v, SpirvExtractError::MissingDecoration { id: 5 }));

    let mut v = b.insts();
    replace(
        &mut v,
        OP_VARIABLE,
        &[4, 5],
        inst(OP_VARIABLE, &[99, 5, SC_STORAGE_BUFFER]),
    );
    cases.push((v, SpirvExtractError::UnknownId { id: 99 }));

    for (insts, expected) in cases {
        let w = module(&insts);
        assert_eq!(old(&w), Err(expected.clone()));
        assert_eq!(new(&w), Err(expected));
    }

    let good = module(&b.insts());
    assert!(good.len() > HEADER_WORDS);
    let mut bad_magic = good.clone();
    bad_magic[0] = 0;
    assert_eq!(new(&bad_magic), Err(SpirvExtractError::BadMagic));
    assert_eq!(old(&bad_magic), Err(SpirvExtractError::BadMagic));
    assert_eq!(new(&[]), Err(SpirvExtractError::TooShort { words: 0 }));
    let truncated = &good[..good.len() - 1];
    assert!(new(truncated).is_err());
    assert_eq!(new(truncated), as_known(old(truncated)));

    // 失敗の順は既存の関数の順のまま。
    let mut bool_then_block = odd_element(Buf::f32_runtime().at(0, 0, 10), OP_TYPE_BOOL);
    bool_then_block.extend(block_array(Buf::f32_runtime().at(0, 1, 20)));
    let w = module(&bool_then_block);
    assert_eq!(old(&w), Err(unsupported(15, UnsupportedShape::Bool)));
    assert_eq!(new(&w), Err(unsupported(25, UnsupportedShape::BlockArray)));

    let mut block_then_bool = block_array(Buf::f32_runtime().at(0, 1, 20));
    block_then_bool.extend(odd_element(Buf::f32_runtime().at(0, 0, 10), OP_TYPE_BOOL));
    let w = module(&block_then_bool);
    let blocked = unsupported(25, UnsupportedShape::BlockArray);
    assert_eq!(old(&w), Err(blocked.clone()));
    assert_eq!(new(&w), Err(blocked));
}

#[test]
fn a_runtime_array_stays_unsized_and_a_duplicate_binding_is_rejected() {
    let w = module(&flat(&[Buf::f32_runtime().at(0, 0, 10)]));
    let got = new(&w).unwrap();
    assert!(matches!(
        got.as_slice(),
        [BindingOperand::Known(ExtractedOperand {
            byte_length: ByteLength::Unsized,
            ..
        })]
    ));

    let mut known_bool = flat(&[Buf::f32_runtime().at(1, 2, 10)]);
    known_bool.extend(odd_element(Buf::f32_runtime().at(1, 2, 20), OP_TYPE_BOOL));
    let w = module(&known_bool);
    let dup = Err(SpirvExtractError::DuplicateBinding { set: 1, binding: 2 });
    assert_eq!(new(&w), dup);
    // 既存の関数は重複の検査より先に不明の形で失敗する。
    assert_eq!(old(&w), Err(unsupported(25, UnsupportedShape::Bool)));

    let mut both = odd_element(Buf::f32_runtime().at(0, 3, 10), OP_TYPE_BOOL);
    both.extend(odd_element(Buf::f32_runtime().at(0, 3, 20), OP_TYPE_STRUCT));
    assert_eq!(
        new(&module(&both)),
        Err(SpirvExtractError::DuplicateBinding { set: 0, binding: 3 })
    );
}

fn check_consistent(w: &[u32]) {
    let o = old(w);
    let n = new(w);
    let is_odd = |e: &SpirvExtractError| {
        matches!(
            e,
            SpirvExtractError::Unsupported {
                shape: UnsupportedShape::Bool
                    | UnsupportedShape::VectorOrMatrix
                    | UnsupportedShape::StructElement,
                ..
            }
        )
    };
    match &o {
        Ok(_) => assert_eq!(n, as_known(o.clone())),
        Err(e) if !is_odd(e) => assert_eq!(n, Err(e.clone())),
        Err(_) => {}
    }
    match &n {
        Ok(v) => {
            for pair in v.windows(2) {
                assert!(pair[0].key() < pair[1].key());
            }
        }
        Err(e) => assert!(!is_odd(e)),
    }
}

#[test]
fn every_prefix_of_a_module_is_classified_without_panic() {
    let mut insts = flat(&[
        Buf::f32_runtime().at(0, 0, 10),
        Buf::f32_fixed(3).at(0, 1, 20),
    ]);
    insts.extend(odd_element(Buf::f32_runtime().at(1, 0, 30), OP_TYPE_BOOL));
    insts.extend(odd_element(Buf::f32_runtime().at(1, 1, 40), OP_TYPE_VECTOR));
    let good = module(&insts);
    for n in 0..=good.len() {
        check_consistent(&good[..n]);
    }
    let fixed_values = [0, 1, 2, 12, 0x7FFF_FFFF, 0x8000_0000, 0x0001_0000, u32::MAX];
    for pos in 0..good.len() {
        let orig = good[pos];
        let mut values = fixed_values.to_vec();
        values.push(orig | 0xFFFF_0000);
        values.push(orig.wrapping_add(0x0001_0000));
        values.push(orig & 0xFFFF);
        for v in values {
            let mut w = good.clone();
            w[pos] = v;
            check_consistent(&w);
        }
    }
}

#[test]
fn the_old_function_keeps_its_signature_and_behavior() {
    let f: fn(&[u32]) -> Result<Vec<ExtractedOperand>, SpirvExtractError> =
        extract_storage_buffer_operands;
    let got = f(&module(&flat(&[Buf::f32_runtime().at(0, 1, 10)]))).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].set, got[0].binding), (0, 1));
    assert_eq!(got[0].byte_length, ByteLength::Unsized);
}

#[test]
fn unknown_elements_still_get_the_length_stride_and_constant_checks() {
    for kind in [OP_TYPE_BOOL, OP_TYPE_VECTOR, OP_TYPE_MATRIX, OP_TYPE_STRUCT] {
        let at = |b: Buf| odd_element(b.at(0, 0, 0), kind);
        let id = Buf::f32_fixed(3).var_id();

        // 長さ 0 の固定配列
        let w = module(&at(Buf::f32_fixed(0)));
        assert_eq!(
            new(&w),
            Err(unsupported(id, UnsupportedShape::InvalidLength))
        );
        // ArrayStride が 0
        let w = module(&at(Buf {
            stride: Some(0),
            ..Buf::f32_runtime()
        }));
        assert_eq!(new(&w), Err(unsupported(id, UnsupportedShape::ZeroStride)));
        // 固定長で ArrayStride が無い
        let w = module(&at(Buf {
            stride: None,
            ..Buf::f32_fixed(3)
        }));
        assert_eq!(
            new(&w),
            Err(unsupported(id, UnsupportedShape::MissingArrayStride))
        );
        // 長さの定数が未定義
        let mut v = at(Buf::f32_fixed(3));
        remove(&mut v, OP_CONSTANT, &[]);
        assert_eq!(
            new(&module(&v)),
            Err(unsupported(id, UnsupportedShape::LengthNotConstant))
        );
        // 正常な固定長は Unknown のまま
        assert!(matches!(
            new(&module(&at(Buf::f32_fixed(3)))).as_deref(),
            Ok([BindingOperand::Unknown { .. }])
        ));
    }
}

const OP_ENTRY_POINT: u16 = 15;
const EM_VERTEX: u32 = 0;
const EM_FRAGMENT: u32 = 4;
const EM_GL_COMPUTE: u32 = 5;
const V1_3: u32 = 0x0001_0300;
const V1_4: u32 = 0x0001_0400;

fn module_v(version: u32, insts: &[Inst]) -> Vec<u32> {
    let mut w = module(insts);
    w[1] = version;
    w
}

/// `OpEntryPoint` を作る。名前は下位のバイトから詰め、NUL 終端と語の詰め物を付ける。
fn entry(model: u32, func: u32, name: &[u8], interface: &[u32]) -> Inst {
    let mut bytes = name.to_vec();
    bytes.push(0);
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
    let mut ops = vec![model, func];
    ops.extend(
        bytes
            .chunks(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])),
    );
    ops.extend_from_slice(interface);
    inst(OP_ENTRY_POINT, &ops)
}

fn for_entry(w: &[u32], name: &str) -> New {
    extract_storage_buffer_bindings_for_entry(w, name)
}

fn int_buf() -> Buf {
    Buf {
        elem: Elem::Int(32, true),
        ..Buf::f32_fixed(8)
    }
}

// ART-59
#[test]
fn an_entry_point_narrows_the_variables_on_spirv_1_4_and_later() {
    let x = Buf::f32_runtime().at(0, 0, 10);
    let y = Buf::f32_runtime().at(0, 1, 20);
    let z = int_buf().at(0, 0, 30);
    let mut insts = vec![
        entry(EM_GL_COMPUTE, 1, b"a", &[x.var_id(), y.var_id()]),
        entry(EM_GL_COMPUTE, 2, b"b", &[z.var_id()]),
    ];
    insts.extend(flat(&[x, y, z]));
    insts.extend(odd_element(Buf::f32_runtime().at(1, 0, 40), OP_TYPE_BOOL));
    let w = module_v(V1_4, &insts);
    assert_eq!(
        for_entry(&w, "a"),
        Ok(vec![known_f32(0, 0), known_f32(0, 1)])
    );
    let b = for_entry(&w, "b").unwrap();
    assert_eq!(b.len(), 1);
    assert!(matches!(
        b[0],
        BindingOperand::Known(ExtractedOperand {
            set: 0,
            binding: 0,
            element: ScalarKind::Int { .. },
            ..
        })
    ));
    // 絞らない関数は同じ（set, binding）で失敗する。
    assert!(matches!(
        new(&w),
        Err(SpirvExtractError::DuplicateBinding { .. })
    ));
}

#[test]
fn an_entry_point_does_not_narrow_before_spirv_1_4() {
    let x = Buf::f32_runtime().at(0, 0, 10);
    let y = Buf::f32_runtime().at(0, 1, 20);
    let mut insts = vec![entry(EM_GL_COMPUTE, 1, b"a", &[x.var_id()])];
    insts.extend(flat(&[x, y]));
    let w = module_v(V1_3, &insts);
    assert_eq!(
        for_entry(&w, "a"),
        Ok(vec![known_f32(0, 0), known_f32(0, 1)])
    );
    let z = int_buf().at(0, 0, 30);
    let mut dup = vec![entry(EM_GL_COMPUTE, 1, b"a", &[x.var_id()])];
    dup.extend(flat(&[x, z]));
    assert!(matches!(
        for_entry(&module_v(V1_3, &dup), "a"),
        Err(SpirvExtractError::DuplicateBinding { set: 0, binding: 0 })
    ));
}

// ART-59
#[test]
fn an_unknown_or_non_compute_entry_name_is_rejected() {
    let x = Buf::f32_runtime().at(0, 0, 10);
    for version in [V1_3, V1_4] {
        let build = |entries: Vec<Inst>| {
            let mut insts = entries;
            insts.extend(flat(&[x]));
            module_v(version, &insts)
        };
        let w = build(vec![entry(EM_GL_COMPUTE, 1, b"a", &[x.var_id()])]);
        assert_eq!(
            for_entry(&w, "missing"),
            Err(SpirvExtractError::EntryPointNotFound)
        );
        let w = build(vec![
            entry(EM_VERTEX, 1, b"a", &[]),
            entry(EM_FRAGMENT, 2, b"a", &[]),
        ]);
        assert_eq!(
            for_entry(&w, "a"),
            Err(SpirvExtractError::EntryPointNotFound)
        );
        let w = build(vec![
            entry(EM_GL_COMPUTE, 1, b"a", &[x.var_id()]),
            entry(EM_GL_COMPUTE, 2, b"a", &[x.var_id()]),
        ]);
        assert!(matches!(
            for_entry(&w, "a"),
            Err(SpirvExtractError::DuplicateDefinition { .. })
        ));
    }
    let text = SpirvExtractError::EntryPointNotFound.to_string();
    assert!(!text.is_empty() && text.is_ascii() && !text.contains('\n'));
    assert!(!text.contains("missing"));
}

#[test]
fn entry_names_are_decoded_across_word_boundaries() {
    let x = Buf::f32_runtime().at(0, 0, 10);
    for name in ["", "abc", "abcd", "abcdefg", "abcdefgh"] {
        let mut insts = vec![
            entry(EM_GL_COMPUTE, 1, name.as_bytes(), &[x.var_id()]),
            entry(EM_GL_COMPUTE, 2, b"other", &[]),
        ];
        insts.extend(flat(&[x]));
        let w = module_v(V1_4, &insts);
        assert_eq!(for_entry(&w, name), Ok(vec![known_f32(0, 0)]), "{name:?}");
    }
    // 終端の NUL が命令の中に無い。
    let base = flat(&[x]);
    let mut insts = vec![inst(OP_ENTRY_POINT, &[EM_GL_COMPUTE, 1, 0x6161_6161])];
    insts.extend(base.clone());
    let w = module_v(V1_4, &insts);
    assert!(matches!(
        for_entry(&w, "aaaa"),
        Err(SpirvExtractError::MissingOperands {
            opcode: OP_ENTRY_POINT,
            ..
        })
    ));
    // 既存の 2 関数は入口の命令の有無で結果が変わらない。
    let without = module_v(V1_4, &base);
    assert_eq!(new(&w), new(&without));
    assert_eq!(old(&w), old(&without));
}

#[test]
fn an_interface_id_that_is_not_a_variable_is_rejected() {
    let x = Buf::f32_runtime().at(0, 0, 10);
    for bad in [x.elem_id(), 999] {
        let mut insts = vec![entry(EM_GL_COMPUTE, 1, b"a", &[x.var_id(), bad])];
        insts.extend(flat(&[x]));
        assert_eq!(
            for_entry(&module_v(V1_4, &insts), "a"),
            Err(SpirvExtractError::UnknownId { id: bad })
        );
    }
}

#[test]
fn every_prefix_of_a_module_with_entry_points_is_classified_without_panic() {
    let x = Buf::f32_runtime().at(0, 0, 10);
    let y = Buf::f32_fixed(3).at(0, 1, 20);
    let mut insts = vec![
        entry(EM_GL_COMPUTE, 1, b"main", &[x.var_id(), y.var_id()]),
        entry(EM_VERTEX, 2, b"main", &[]),
    ];
    insts.extend(flat(&[x, y]));
    insts.extend(odd_element(Buf::f32_runtime().at(1, 0, 40), OP_TYPE_BOOL));
    let good = module_v(V1_4, &insts);
    let check = |w: &[u32]| {
        if let Ok(v) = for_entry(w, "main") {
            for pair in v.windows(2) {
                assert!(pair[0].key() < pair[1].key());
            }
        }
        check_consistent(w);
    };
    for n in 0..=good.len() {
        check(&good[..n]);
    }
    let fixed_values = [0, 1, 2, 12, 0x7FFF_FFFF, 0x8000_0000, 0x0001_0000, u32::MAX];
    for pos in 0..good.len() {
        let orig = good[pos];
        let mut values = fixed_values.to_vec();
        values.push(orig | 0xFFFF_0000);
        values.push(orig.wrapping_add(0x0001_0000));
        values.push(orig & 0xFFFF);
        for v in values {
            let mut w = good.clone();
            w[pos] = v;
            check(&w);
        }
    }
}
