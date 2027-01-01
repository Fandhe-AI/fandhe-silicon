# Vulkan の成果物からオペランドの宣言を取り出す道具（TASK-98・TASK-513）の所在と現状の事実

SPIR-V のモジュールから storage buffer の宣言を取り出す検証用の道具について、本リポのコードと公開テストから説明できる振る舞いを記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-98・TASK-513。ポインタのみ）。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 置き場と有効になる条件

- 実装: `crates/contract/src/backend_vulkan/spirv_operands.rs`。`crates/contract/src/backend_vulkan.rs` の `#[cfg(feature = "test-support")] pub mod spirv_operands;` で公開する
- 有効になる条件: feature `backend-vulkan` と `test-support` の両方が有効で、wasm32 でないこと（Apple の target では `backend-vulkan-portability` も要る。[vulkan-apple-build](vulkan-apple-build.md)）。`test-support` なしのビルドには入らない
- 統合テスト: `crates/contract/tests/backend_vulkan_spirv_operands.rs`。`crates/contract/Cargo.toml` の `[[test]]` で `required-features = ["backend-vulkan", "test-support"]`
- 統合テスト（binding ごとの関数）: `crates/contract/tests/backend_vulkan_spirv_bindings.rs`。同じ `required-features`
- `unsafe`: 使わない（`#![forbid(unsafe_code)]`）。`crates/contract/tests/backend_vulkan_unsafe_count.rs` の期待値の表に個数 0 の行がある（[unsafe-policy](unsafe-policy.md)）

## 公開面

| 名前 | 内容 |
| ---- | ---- |
| `extract_storage_buffer_operands(&[u32]) -> Result<Vec<ExtractedOperand>, SpirvExtractError>` | 語の列を借用で受け、storage buffer の宣言を（set, binding）の昇順で返す |
| `extract_storage_buffer_bindings(&[u32]) -> Result<Vec<BindingOperand>, SpirvExtractError>` | 語の列を借用で受け、宣言を（set, binding）ごとに（set, binding）の昇順で返す。要素が Bool・vector / matrix・struct の変数は `Unknown` で返す |
| `extract_storage_buffer_bindings_for_entry(&[u32], &str) -> Result<Vec<BindingOperand>, SpirvExtractError>` | 戻りは上と同じ。名前で選んだ `GLCompute` の入口に絞る（版 1.4 以上） |
| `BindingOperand` | `Known(ExtractedOperand)` / `Unknown { set, binding, shape }`（`non_exhaustive`）。`key()` が（set, binding）を返す |
| `ExtractedOperand` | `set`・`binding`・`element`（`ScalarKind`）・`element_bytes`・`array_stride`（`Option<u32>`）・`byte_length`（`ByteLength`）。フィールドは `pub` で、`Debug`・`Clone`・`PartialEq`・`Eq` を持つ |
| `ScalarKind` | `Float { bits }` / `Int { bits, signed }`（`non_exhaustive`） |
| `ByteLength` | `Fixed(u64)`（固定長の配列）/ `Unsized`（runtime array。0 や推測で埋めない）（`non_exhaustive`） |
| `UnsupportedShape` | 取り出しの対象外の形の種別（`non_exhaustive`） |
| `SpirvExtractError` | 入力の拒否の種別（`non_exhaustive`）。`Display`（英語）と `std::error::Error` を実装する |

## 取り出す内容と対象

- 対象は storage class が `StorageBuffer` の変数で、`Block` 装飾の struct がメンバー 1 つ（配列または runtime array）だけを持つ形。そのメンバーの `Offset` は 0
- 要素の型は浮動小数点か整数で、ビット幅は 8 の倍数。`element_bytes` はビット幅から求める
- 固定長の配列の `byte_length` は `Fixed(長さ × ArrayStride)`。runtime array は `Unsized`
- 並びは（set, binding）の昇順
- 対象でない storage class の変数（push constant・`Uniform` + `Block` を含む）はエラーにせず結果から外す。`extract_storage_buffer_operands` と `extract_storage_buffer_bindings` はモジュール全体の変数が対象で、エントリポイントでの絞り込みはしない

## 対象外の形と拒否する入力

対象外の形は `SpirvExtractError::Unsupported { id, shape }` で返す。`shape`（`UnsupportedShape`）の種別は次のとおり。

| 種別 | 形 |
| ---- | -- |
| `Bool`・`VectorOrMatrix`・`StructElement` | 要素が bool・vector / matrix・struct |
| `BitWidth` | ビット幅が 0 か 8 の倍数でない |
| `BlockArray`・`BlockShape` | block の配列、メンバーが「配列 1 つ」でない block、`Block` 装飾が無い |
| `NonZeroMemberOffset`・`MissingMemberOffset` | メンバーの `Offset` が 0 でない、`Offset` が無い |
| `OtherType` | 上のどれでもない型 |
| `LegacyBufferBlock` | `Uniform` + `BufferBlock` |
| `LengthNotConstant`・`InvalidLength` | 配列の長さが 32 ビット整数の 1 語の定数でない、正でない |
| `ZeroStride`・`MissingArrayStride`・`StrideSmallerThanElement` | `ArrayStride` が 0、固定長の配列に無い、要素のバイト数より小さい |
| `DecorationGroup` | 装飾グループを使っている（`id` はグループの id） |

そのほかの拒否は `SpirvExtractError` の次の種別で返す。位置は語の番号で持ち、入力の中身は表示に出さない。

| 種別 | 入力 |
| ---- | ---- |
| `TooShort`・`BadMagic`・`ByteOrderReversed` | ヘッダー 5 語に満たない、マジックが違う、逆のバイト順のマジック |
| `ZeroWordCount`・`TruncatedInstruction`・`MissingOperands` | 語数 0 の命令、残りを超える語数、オペランド不足 |
| `UnknownId`・`WrongKind` | 未定義の id、参照先の種類が合わない |
| `StorageClassMismatch`・`MissingDecoration` | pointer と変数の storage class の食い違い、set か binding の欠落 |
| `DuplicateDefinition`・`DuplicateBinding` | 定義・装飾の重複、（set, binding）の重複 |
| `EntryPointNotFound` | 指定した名前の `GLCompute` の入口が無い（名前は表示に出さない） |

## binding ごとの不明を返す関数

- `extract_storage_buffer_bindings` は、set・binding の装飾を解決した後で要素が Bool・vector / matrix・struct の変数を、`BindingOperand::Unknown { set, binding, shape }` として結果に入れる。モジュール全体は失敗させない
- `shape` は `Bool`・`VectorOrMatrix`・`StructElement` のどれか
- 上の 3 つ以外の対象外の形と不正な入力は、`extract_storage_buffer_operands` と同じくモジュール全体の `Err`。失敗の順も同じ（宣言の順で最初の失敗）
- （set, binding）の重複は、`Known` と `Unknown` をまたいでも `DuplicateBinding`
- runtime array は `Unsized`。push constant は含めない
- `extract_storage_buffer_operands` の署名と振る舞いは変わらず、`Unknown` の形があれば従来どおり `Unsupported` で失敗する

## 入口の名前で絞る関数

- `extract_storage_buffer_bindings_for_entry(words, entry_point)` は、全ての `OpEntryPoint` を復号し、execution model が `GLCompute`（5）で名前が `entry_point` とバイトで一致するものを選ぶ。名前は NUL 終端で、語の中は下位のバイトから詰める
- 終端の NUL が命令の中に無い、または入口のオペランドが足りないときは `MissingOperands`（opcode 15）。`GLCompute` 以外の入口も復号するので、その入口でも同じ
- 一致する入口が無ければ `EntryPointNotFound`。`GLCompute` 以外の同名の入口は選ばない。一致が 2 つ以上なら `DuplicateDefinition`（`id` は 2 つ目の入口の関数の id）
- ヘッダーの版の語が 1.4 以上（major・minor が（1, 4）以上）のとき、選んだ入口の interface の id に載る変数だけを対象にする。ほかの変数は形が対象外でも見ない。interface の id が `OpVariable` のどれでもなければ `UnknownId`
- 版が 1.4 より前のときは絞らず、`extract_storage_buffer_bindings` と同じくモジュール全体を対象にする（（set, binding）の重複は `DuplicateBinding`）
- 命令の走査の段で返る失敗（装飾グループ・定義の重複・切り詰めなど）は、入口に関わらずモジュール全体の失敗のまま。入口の命令の有無で、既存の 2 関数の結果は変わらない

## 振る舞いとテストの対応

テストは `crates/contract/tests/backend_vulkan_spirv_operands.rs` の関数。binding ごとの関数の行と、個数の行は別ファイル。

| 振る舞い | テスト |
| -------- | ------ |
| 別 crate から入口に届き、ヘッダーだけのモジュールは空の列を返す | `tool_is_reachable_from_another_crate` |
| 取り出した宣言が、外で組んだ期待値と `==` で一致する | `extracted_operands_equal_expected_declarations` |
| 並びが（set, binding）の昇順になる | `order_is_by_set_then_binding` |
| 読まない命令や対象でない変数が混ざっても、storage buffer だけが返る | `compiler_like_module_yields_only_storage_buffers` |
| 型を共有する変数もそれぞれ返る | `variables_sharing_types_are_each_extracted` |
| 浮動小数点・整数の幅と符号が `ScalarKind` と `element_bytes` に写る | `scalar_kinds_and_element_bytes` |
| runtime array は `Unsized` で、0 にならない | `runtime_array_is_unsized_never_zero` |
| 固定長は長さ × stride で、最大の長さと stride でも溢れず `Fixed` で返る | `fixed_length_is_count_times_stride`、`largest_length_and_stride_do_not_overflow` |
| 長さの符号付き・符号なしの境界と 0 は `InvalidLength` の判定に従う | `signed_length_boundaries` |
| 長さが素の定数でない形は `LengthNotConstant` | `length_that_is_not_a_plain_constant_is_rejected` |
| stride が 0・要素より小さい・無いときの扱い | `stride_boundaries` |
| 5 語に満たない入力は `TooShort`。マジック違いと逆のバイト順の区別 | `inputs_shorter_than_header`、`magic_is_checked_after_length` |
| 入力の全部の接頭辞が panic せず分類される | `every_prefix_is_classified_without_panic` |
| 語数 0、残りを超える語数が位置付きのエラーになる | `zero_word_count_reports_its_offset`、`word_count_beyond_the_module` |
| 読む命令のオペランド不足が位置と opcode の付いたエラーになる | `too_few_operands_for_each_instruction_the_tool_reads` |
| 各位置の語を差し替えた入力で panic せず、成功なら（set, binding）が狭義の昇順、失敗なら表示が空でない ASCII | `single_word_corruption_never_panics` |
| 未定義の id、pointer でない型、set か binding の欠落 | `undefined_ids_are_reported`、`variable_type_that_is_not_a_pointer`、`missing_set_or_binding` |
| 装飾・定義の重複、（set, binding）の重複、storage class の食い違い（両方向） | `duplicate_decorations_are_rejected`、`duplicate_binding_reports_set_and_binding`、`storage_class_mismatch_in_both_directions` |
| `UnsupportedShape` の各種別を返す（`non_exhaustive` のため網羅は機械で確かめられず、手で保つ） | `unsupported_element_shapes_are_reported`、`unsupported_block_shapes_are_reported`、`unsupported_other_types_are_reported`、`unsupported_legacy_buffer_block_is_reported`、`unsupported_length_and_stride_shapes_are_reported`、`decoration_groups_are_rejected_with_the_group_id` |
| 対象でない storage class の変数（push constant を含む）と `Uniform` + `Block` はエラーにせず外れる | `non_storage_buffer_variables_are_skipped` |
| エラーが `std::error::Error` で、表示が空でない ASCII の 1 行 | `errors_are_std_errors_with_ascii_display` |
| binding ごとの関数: 対応済みのモジュールで既存の関数の結果を `Known` に包んだものと一致する | `bindings_of_a_supported_module_equal_the_old_function_as_known`（`backend_vulkan_spirv_bindings.rs`） |
| binding ごとの関数: 3 つの形が binding ごとに `Unknown` になり、既存の関数は従来どおり失敗する | `unsupported_bool_vector_matrix_and_struct_elements_become_unknown_per_binding`（同上） |
| binding ごとの関数: ほかの対象外の形と不正な入力は既存の関数と同じ `Err`、失敗の順も同じ | `other_unsupported_shapes_and_malformed_input_still_fail_the_whole_module`（同上） |
| binding ごとの関数: runtime array は `Unsized`、`Known` と `Unknown` をまたぐ重複は `DuplicateBinding` | `a_runtime_array_stays_unsized_and_a_duplicate_binding_is_rejected`（同上） |
| binding ごとの関数: 全部の接頭辞と 1 語の差し替えで panic せず、既存の関数と整合する | `every_prefix_of_a_module_is_classified_without_panic`（同上） |
| 既存の関数の署名と振る舞いが変わらない | `the_old_function_keeps_its_signature_and_behavior`（同上） |
| 入口の関数: 版 1.4 以上で interface の変数だけに絞る（同じ（set, binding）の別の入口の変数と重ならない） | `an_entry_point_narrows_the_variables_on_spirv_1_4_and_later`（同上） |
| 入口の関数: 版 1.4 より前は絞らない | `an_entry_point_does_not_narrow_before_spirv_1_4`（同上） |
| 入口の関数: 名前が無い・`GLCompute` 以外・同名が 2 つは拒否 | `an_unknown_or_non_compute_entry_name_is_rejected`（同上） |
| 入口の関数: 名前を語の境界をまたいで復号し、終端が無ければ拒否 | `entry_names_are_decoded_across_word_boundaries`（同上） |
| 入口の関数: interface の id が変数でなければ `UnknownId` | `an_interface_id_that_is_not_a_variable_is_rejected`（同上） |
| 入口の関数: 全部の接頭辞と 1 語の差し替えで panic しない | `every_prefix_of_a_module_with_entry_points_is_classified_without_panic`（同上） |
| 道具のファイルの `unsafe` の個数が 0 | `backend_vulkan_unsafe_count_matches_expected`（`crates/contract/tests/backend_vulkan_unsafe_count.rs`） |

公開テストの入力は、テストコードの中で手組みした SPIR-V の語の列だけで、バイナリのファイル・外部の道具・GPU の実機には依らない。
命令・装飾・storage class の番号は Khronos の公開の SPIR-V 仕様のもので、テスト側で独立に持つ。

## 確かめ方

worktree のルートで実行する。

- `make verify`: `--all-features` で fmt・clippy・test を流す（統合テストを含む）
- `cargo test --locked -p fandhe-silicon-contract --features backend-vulkan,test-support`: 道具の単体テスト・統合テスト・`unsafe` の個数テスト
- `cargo test --locked -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_spirv_operands`: 統合テストだけ
- `cargo test --locked -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_spirv_bindings`: binding ごとの関数と入口の関数の統合テストだけ
- `make build-profiles`: feature の組ごとのビルド。`backend-vulkan` だけの組・wasm32 の組では道具はコンパイル対象外
- `make check`: editorconfig-checker と shellcheck

## 関連

- [unsafe-policy](unsafe-policy.md)・[workspace-boundary](workspace-boundary.md)・[parity-tool](parity-tool.md)（`test-support` の裏の公開の前例）
- [spec-confidentiality](../.claude/rules/spec-confidentiality.md)・[dependency-policy](../.claude/rules/dependency-policy.md)・[security](../.claude/rules/security.md)
