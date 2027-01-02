# Metal の背後実装の WGSL の入力（TASK-496）の所在と本リポの現状

Metal の背後実装が `PipelineInput::Wgsl` を受ける入口、投入の記録の照らし、診断について、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。

## 所在

実装は `crates/contract/src/backend_metal.rs`。関数と型は `git grep -n '<名前>' -- crates` で引く。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入口 | `with_msl_input` が `Wgsl`・`WgslWithOptions`（`wgsl_request` が選ぶ）を `translate_wgsl` で MSL（`TranslatedMsl`）にしてから、作る操作の本体へ渡す。変換の口は `wgsl_translator` が返す `WgslToMsl`、拒否の理由の前置きは `mark_translated_rejection`。`create_pipeline` と `create_pipeline_reported` の本体は `create_pipeline_of` | `git grep -n -e 'fn with_msl_input' -e 'fn translate_wgsl' -e 'fn wgsl_translator' -e 'type WgslToMsl' -e 'struct TranslatedMsl' -e 'fn mark_translated_rejection' -e 'fn create_pipeline_of' crates/contract/src/backend_metal.rs` |
| 投入 | `WgslDispatch`・`WgslBuffer`・`check_wgsl_dispatch`・`is_passed`・`record_arguments`・`passed_bindings`・`record_dispatch` | `git grep -n -e 'struct WgslDispatch' -e 'struct WgslBuffer' -e 'fn check_wgsl_dispatch' -e 'fn is_passed' -e 'fn record_arguments' -e 'fn passed_bindings' -e 'fn record_dispatch' crates/contract/src/backend_metal.rs` |
| 宣言 | `declared_for_kernel`（`create_pipeline_checked` が reflection と比べる宣言を選ぶ） | `git grep -n 'declared_for_kernel' crates/contract/src/backend_metal.rs` |
| 診断 | `wgsl_diagnostics`（`compile_diagnostics` の `Wgsl` の分岐が呼ぶ） | `git grep -n 'wgsl_diagnostics' crates/contract/src/backend_metal.rs` |
| core の口 | `validate_compute_for_slots`・`compile_diagnostics_for_slots`・`ValidatedCompute::storage_buffers` | `git grep -n -e 'fn validate_compute_for_slots' -e 'fn compile_diagnostics_for_slots' -e 'fn storage_buffers' crates/core/src/wgsl` |
| feature | 契約の crate の `backend-metal` は `wgsl` を含む | `git grep -n '^backend-metal' crates/contract/Cargo.toml` |

関連の頁は [metal-dispatch-record](./metal-dispatch-record.md)・[metal-create-pipeline-checked](./metal-create-pipeline-checked.md)・[compile-diagnostics](./compile-diagnostics.md)・[wgsl-compile-diagnostics](./wgsl-compile-diagnostics.md)・[wgsl-validation](./wgsl-validation.md)・[cuda-wgsl-input](./cuda-wgsl-input.md)。

## 段の順

`Wgsl`・`WgslWithOptions` の入力が `with_msl_input` を通る作る操作は、`create_pipeline`・`create_pipeline_reported`・`create_pipeline_checked`・`create_pipeline_with_requirements` の 4 つ。
`create_pipeline_checked_with_requirements` は Metal では上書きが無い。core の既定の本体が `validate_declared_operands` で宣言を配置に照らしてから `create_pipeline_with_requirements` を呼び、reflection とは比べない。

次の順に進み、失敗した段で止まる。

| 順 | 段 | 所在 |
| -- | -- | ---- |
| 1 | ロストの照らし | 各操作の `check_not_lost` |
| 2 | 操作ごとの前の照らし。`create_pipeline_checked` は `slots` の重複・宣言の件数と次元数・配置との一致、`create_pipeline_with_requirements` は実験機能の承諾（承諾の無い device で実験機能を宣言すれば `InvalidArgument`）、続けて要求のまとめ | `check_unique_slots`・`validate_declared_operands`・`check_layout_matches_declared`・`check_experimental_use`・`merge_requirements` |
| 3 | 変換の口の有無。無ければ選択もソースも読まずに、元の入力のまま本体へ渡す。あれば続けて選択（`Wgsl` の選択は既定で、検査は 2 つともあり） | `with_msl_input` の `__backend_check_wgsl_options` |
| 4 | 配置の `slots` の重複。続けて `create_pipeline_with_requirements` に渡した能力の要求（ほかの 3 つは空で、問い合わせない） | `with_msl_input` の `check_unique_slots`・`check_requirements` |
| 5 | 検証（定数は空の列） | `translate_wgsl` の `validate_compute_for_slots` |
| 6 | バッファの型の大きさと整列の読み出し | `translate_wgsl` の `storage_buffers` |
| 7 | 変換 | `translate_wgsl` |
| 8 | 変換した MSL を、数学モードが `Safe` の `MslWithOptions` の入力として、MSL の入力と同じ本体へ渡す | `TranslatedMsl::as_input` |

- `create_pipeline_reported` に入れ物を渡したときは、1 より前に `check_cache_operation`（ロストもこの中で照らす）と `own_cache` で入れ物を照らす
- `create_pipeline_with_requirements` の本体は、8 でも同じ要求を照らす
- `create_pipeline_checked` の reflection と宣言の比べは、8 の本体の中にあり、変換より後になる
- 変換の口が受け取るのは、検証を通った型 `ValidatedCompute` だけで、ソースの文字列は受け取らない
- 本体へ渡す入口点の名前は、変換の口が返した名前。`pipeline_compile_info` が返すのは、渡された WGSL の入口点の名前（`WgslDispatch` の `entry_point`）
- 変換の口（`wgsl_translator`）は、単体試験のビルドでは `MetalDevice` の欄、ほかのビルドでは `wgsl_translator_of`。後者は `Wgsl` だけに core の変換を返す

## 失敗の値

| 段 | 条件 | 値 |
| -- | ---- | -- |
| 3 | 変換の口が無い。単体試験のほかのビルドでは `WgslWithOptions`（本体の入力の分類が返す） | `Unsupported { op: "create_pipeline", backend: Metal }` |
| 3 | 選択がループの打ち切りなし | `InvalidCombination`。ソースは読まない |
| 4 | `slots` の重複 | `InvalidArgument` |
| 4 | 能力の要求の不足（最初の 1 件） | `CapabilityInsufficient`。ソースは読まない |
| 5 | 入口点の名前に NUL がある | `InvalidArgument` |
| 5 | 検証の拒否（構文・型・入口点の名前・束縛の番号・上限など。上限の値が能力問合せで読めないときを含む） | `ArtifactRejected { kind: "wgsl" }` |
| 5 | 受けない束縛（下の「受けない束縛」の `binding_array` の場合を除く） | `Unsupported { op: "create_pipeline", backend: Metal }` |
| 6 | 大きさと整列の無い型のバッファ | `ArtifactRejected { kind: "wgsl-translate" }`。`reason` は `a storage buffer type has no host-visible layout` |
| 7 | 変換が長さの列の番号を返したのに、バッファが無いか、バッファか列の番号が 30 を超えるか、列の番号がバッファの番号と重なる | `ArtifactRejected { kind: "wgsl-translate" }`。`reason` は `the index of the buffer length argument is not valid` |
| 7 | 変換の失敗 | `ArtifactRejected { kind: "wgsl-translate" }`。`reason` は変換が返した固定の英語の句だけ |
| 8 | 変換の後の `msl`・`binary-archive`・`compute-pipeline` の拒否 | `kind` は変えず、`reason` の頭に `translated from WGSL: ` が付く |
| 8 | ほかの失敗 | MSL の入力と同じ値（前置きは付かない） |

WGSL でない入力には前置きは付かない。

## 受けない束縛

入口点から届く `var` のうち受けるのは、`var<private>`・`var<workgroup>` と、`@group(0)` の `var<storage>`（`binding_array` を除く）だけ（`validate_compute_for_slots`）。
ほかが 1 つでもあれば `Unsupported`（試験 `a_uniform_buffer_is_unsupported` は `var<uniform>` で照らす）。
受けない `var` のうち宣言の順で最初の 1 つが `binding_array` で、要素の種類が要る機能が足りなければ、`Unsupported` ではなく機能名が載る `ArtifactRejected { kind: "wgsl" }`（[wgsl-validation](wgsl-validation.md) の「束縛と上限」）。
受ける束縛だけのソースで、`@binding(n)` の `n` が `slots` に無ければ `ArtifactRejected { kind: "wgsl" }`。
`slots` だけにある番号は拒否しない。

## 投入の照らしと、渡さない引数

WGSL から作ったパイプラインは、表の項目が `WgslDispatch`（`@workgroup_size` と、入口点から届くバッファの番号・型の最小の大きさ・整列、長さの列を渡す番号）を持つ。
`record_dispatch`（`dispatch_ex` と `dispatch_indirect_ex` の共通の本体）は、`check_dispatch_args` が通った後、記録の前に `check_wgsl_dispatch` で照らす。
順は次のとおりで、どれも `InvalidArgument`。

1. `threads_per_threadgroup` が `@workgroup_size` と一致する
2. 共有メモリが無い（長さ 0 の指定も断る）
3. バッファの番号に定数を渡していない
4. バッファの番号の昇順に、束縛の offset が型の整列の倍数で、offset から後の長さが型の最小の大きさ以上

値と文の表は [metal-dispatch-record](./metal-dispatch-record.md) の「WGSL から作ったパイプラインの照らし」にある。

- WGSL がバッファとして使わない番号に渡した物にも、ほかの照らしは掛かる
- その番号の束縛と定数は encoder に設定しない。束縛は記録に `passed` が `false` で残り、投入の前の解放の照らしと、投入の完了までの使用中の数えに入る。定数は記録しない
- 変換した MSL がバッファの長さの列を受けるとき（`TranslatedMsl` の `lengths`）、`record_arguments` が、入口点から届くバッファの「長さ − offset」のバイト数を、番号の昇順に 8 バイト（リトルエンディアンの符号なし整数）ずつ並べ、その番号の定数として記録に足す。投入ごとに束縛から計算し、利用者の値は使わない。その番号に利用者が渡した束縛と定数は、上の行のとおり設定しない
- `create_pipeline_checked` が reflection と比べるのは、WGSL がバッファとして使う番号の宣言だけ（`declared_for_kernel`）。reflection からは長さの列の引数を除く（`reflection_without_lengths`）
- WGSL でない入力から作ったパイプラインは `WgslDispatch` を持たず、全部の束縛と定数を渡す
- 利用者のカーネルを走らせる門 `DISPATCH_EXECUTION_ENABLED` は `cfg!(test)`、`PRODUCT_RUNNABLE_ORIGINS` は空

## 診断

`compile_diagnostics` の `Wgsl` の入力は、ロスト、入口点の名前の NUL、`slots` の重複、検証の順に照らす。
変換の口も Metal の API も呼ばず、パイプラインを作らない。製品のビルドでも同じ。
値の表は [wgsl-compile-diagnostics](./wgsl-compile-diagnostics.md) の Metal の節にある。

## 試験の一覧と件数

件数は base `5c77a6e0` の試験の宣言で数える。

| 場所 | 件数 | `cfg` / feature | device |
| ---- | ---- | --------------- | ------ |
| `mod wgsl_input_tests` | 18（`ignore` 0）。base の後に `a_declared_shortage_is_returned_before_the_source_is_read`・`the_buffer_lengths_are_computed_from_the_bindings`・`a_length_index_that_is_taken_or_out_of_range_is_rejected`・`the_length_argument_is_not_compared_with_the_declarations` と、[wgsl-msl](./wgsl-msl.md) の「Metal の背後実装とのつなぎ」の表の `mod wgsl_input_tests` の 10 本を足した | `cfg(test)` | 触らない |
| `compile_diagnostics_parts_tests::wgsl_is_validated_in_order` | 1 | `cfg(test)` | 触らない |
| `crates/contract/tests/backend_metal_no_recording.rs` の `backend_metal_wgsl_*`（ソースの字句を照らす） | 4。base の後に `backend_metal_wgsl_requirements_are_checked_before_the_translation`・`backend_metal_wgsl_translation_follows_the_selection` を足し、`backend_metal_wgsl_translator_is_absent_outside_unit_tests` を `backend_metal_wgsl_translator_takes_only_the_plain_wgsl_input_outside_unit_tests` に替えた | `backend-metal` | 触らない |
| `device_tests::wgsl_input` | 3（全部 `ignore`） | `cfg(test)` と macOS | 要る |
| `device_tests::wgsl_dispatch` | 4（全部 `ignore`） | `cfg(test)` と macOS | 要る |
| `device_tests::wgsl_compute`（base の後に足した。[wgsl-msl](./wgsl-msl.md)） | 10（全部 `ignore`） | `cfg(test)` と macOS と `test-support` | 要る |
| `crates/contract/tests/backend_metal_device.rs` の `a_wgsl_source_makes_a_pipeline_that_is_not_launched`（base の後に足した。[wgsl-msl](./wgsl-msl.md)） | 1（`ignore`） | `backend-metal,native-blocking-wait` と macOS | 要る |
| `crates/contract/tests/backend_metal_compile_diagnostics.rs` の `empty_wgsl_returns_one_error` と、`lost_device_returns_device_lost` の `wgsl` の行 | 2 | `backend-metal,fault-injection` | 要る |

device の要る試験が照らすこと。

| 試験 | 照らすこと |
| ---- | ---------- |
| `wgsl_diagnostics_compile_nothing` | 変換の口が無くても診断が返り、コンパイルの回数と表が変わらない |
| `wgsl_that_stops_before_compilation_changes_nothing` | 口が無い・検証の拒否・変換の失敗が 4 つの作る操作で同じ値になり、コンパイルの回数と表が変わらない |
| `a_rejection_of_the_translated_msl_is_prefixed` | 変換した MSL の拒否の理由に、4 つの作る操作で前置きが付く |
| `every_creation_runs_the_translated_msl_with_safe_math` | 4 つの作る操作が数学モードだけを設定してコンパイルし、定数の拒否の後の正しい投入が期待の値を書く |
| `unused_slots_are_not_encoded_and_their_buffers_are_kept_until_completion` | 使わない番号に渡した物は encoder に設定されず、そのバッファの `free` は投入の完了まで遅れる（直接と間接の dispatch） |
| `checked_creation_ignores_the_declarations_of_unused_slots` | 使わない番号の宣言は断らず、使う番号の食い違いは断る |
| `wgsl_dispatch_arguments_are_rejected_before_they_are_recorded` | 投入の照らしの拒否で記録が増えない（直接・間接・入れ物を渡して作った物）。MSL から作ったパイプラインは同じ引数を断らない |
| `empty_wgsl_returns_one_error` | 空の WGSL は `Error` 1 件の一覧になる |
| `lost_device_returns_device_lost` の `wgsl` の行 | ロストの後は、入口点の名前に NUL を含む `Wgsl` も `DeviceLost` |

core の側の試験は [wgsl-validation](./wgsl-validation.md)・[wgsl-compile-diagnostics](./wgsl-compile-diagnostics.md) にある。

## 確かめ方

Metal の device に触らない。

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal --lib wgsl_input
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal --lib compile_diagnostics_parts_tests::wgsl
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal --test backend_metal_no_recording backend_metal_wgsl_
cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count
```

macOS 以外では `device_tests` はコンパイルされず、出力に出ない。
Metal の device のある環境では、device の要る試験を次で流す。

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,test-support --lib device_tests::wgsl_ -- --ignored
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,fault-injection --test backend_metal_compile_diagnostics -- --ignored
```

## 確かめ（5/5）

Metal の device の要る試験は流していない。対象は次の squash。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/5 | #22840 | `7fad6505` |
| 2/5 | #23212 | `7da1ded4` |
| 3/5 | #23219 | `ecc56b1e` |
| 追加 | #23226 | `7bb8dec9` |
| 4/5 | #23235 | `af85516d` |
| 追加 2/2 | #23241 | `5c77a6e0` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `5c77a6e0` の 3 つの module の `#[test]`・`#[ignore` の属性の行を数える | 出力 (1) |
| (2) | device に触らない試験 | 「確かめ方」の device に触らないコマンド（Linux で実行） | 出力 (2)。どれも通る |
| (3) | 依存 | 6 つの squash の親との差と `make deps-check` の終了コード | 出力 (3)。`Cargo.lock`・`deps-approved.toml` の差は無く、2/5 は `backend-metal` の feature の列に `wgsl` を足す |
| (4) | unsafe | 6 つの squash の親との差の `unsafe` を含む行を数える | 出力 (4)。どれも 0 行 |
| (5) | CI | `5c77a6e0` を祖先に持つ `da409c92` の main の push の run（`5c77a6e0` の run は cancelled） | 出力 (5)。success |

出力 (1):

```text
$ for m in wgsl_input_tests wgsl_input wgsl_dispatch; do for p in '#\[test\]' '#\[ignore'; do echo "$m $p $(git show 5c77a6e0:crates/contract/src/backend_metal.rs | awk "/^ *mod $m \\{\$/{f=1; e=\$0; sub(/mod.*/, \"}\", e)} f{print} f&&\$0==e{exit}" | grep -c "^[[:space:]]*$p")"; done; done
wgsl_input_tests #\[test\] 18
wgsl_input_tests #\[ignore 0
wgsl_input #\[test\] 3
wgsl_input #\[ignore 3
wgsl_dispatch #\[test\] 4
wgsl_dispatch #\[ignore 4
```

出力 (2)（`running`・`test result:`・試験ごとの行を抜き、各実行の中を `sort` で並べる。実行の順は「確かめ方」の順）:

```text
running 18 tests
test backend_metal::wgsl_input_tests::a_buffer_type_without_a_layout_is_rejected_before_the_translation ... ok
test backend_metal::wgsl_input_tests::a_constant_on_a_buffer_slot_of_the_wgsl_source_is_rejected ... ok
test backend_metal::wgsl_input_tests::a_missing_binding_an_offset_past_the_end_and_a_zero_alignment_are_rejected ... ok
test backend_metal::wgsl_input_tests::a_translation_failure_carries_only_the_returned_phrase ... ok
test backend_metal::wgsl_input_tests::a_uniform_buffer_is_unsupported ... ok
test backend_metal::wgsl_input_tests::accepted_wgsl_reaches_the_body_as_msl_with_safe_math ... ok
test backend_metal::wgsl_input_tests::only_rejections_of_the_translated_source_are_prefixed ... ok
test backend_metal::wgsl_input_tests::only_the_declarations_of_used_slots_are_compared_with_the_kernel ... ok
test backend_metal::wgsl_input_tests::only_wgsl_carries_the_dispatch_facts_with_the_slots_in_ascending_order ... ok
test backend_metal::wgsl_input_tests::other_inputs_are_passed_through_with_a_translator ... ok
test backend_metal::wgsl_input_tests::the_bound_range_is_compared_with_the_size_and_alignment_of_the_wgsl_type ... ok
test backend_metal::wgsl_input_tests::the_earlier_dispatch_check_wins ... ok
test backend_metal::wgsl_input_tests::the_earlier_stage_wins ... ok
test backend_metal::wgsl_input_tests::threadgroup_memory_is_rejected_even_when_empty ... ok
test backend_metal::wgsl_input_tests::threads_that_differ_from_the_workgroup_size_are_rejected ... ok
test backend_metal::wgsl_input_tests::unused_slots_are_not_passed_but_their_buffers_stay_in_use ... ok
test backend_metal::wgsl_input_tests::wgsl_that_fails_validation_is_neither_translated_nor_created ... ok
test backend_metal::wgsl_input_tests::without_a_translator_the_wgsl_input_is_passed_through_unread ... ok
test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 572 filtered out; finished in 0.01s
running 2 tests
test backend_metal::compile_diagnostics_parts_tests::wgsl_is_unsupported_for_compile_diagnostics ... ok
test backend_metal::compile_diagnostics_parts_tests::wgsl_is_validated_in_order ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 588 filtered out; finished in 0.00s
running 4 tests
test backend_metal_wgsl_diagnostics_return_before_the_compilation ... ok
test backend_metal_wgsl_dispatch_check_runs_before_the_recording ... ok
test backend_metal_wgsl_passes_only_the_used_slots ... ok
test backend_metal_wgsl_translator_is_absent_outside_unit_tests ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 32 filtered out; finished in 0.16s
running 1 test
test backend_metal_unsafe_count_matches_expected ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.40s
```

出力 (3):

```text
$ for c in 7fad6505 7da1ded4 ecc56b1e 7bb8dec9 af85516d 5c77a6e0; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml; git diff -U0 $c^ $c -- crates/contract/Cargo.toml | grep '^[-+]backend-metal'; done
== 7fad6505
== 7da1ded4
-backend-metal = ["contract-core", "sync-request", "dep:objc2", "dep:objc2-foundation", "dep:objc2-metal", "dep:objc2-core-graphics"]
+backend-metal = ["contract-core", "sync-request", "dep:objc2", "dep:objc2-foundation", "dep:objc2-metal", "dep:objc2-core-graphics", "wgsl"]
== ecc56b1e
== 7bb8dec9
== af85516d
== 5c77a6e0
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in 7fad6505 7da1ded4 ecc56b1e 7bb8dec9 af85516d 5c77a6e0; do echo "$c $(git diff -U0 $c^ $c -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe)"; done
7fad6505 0
7da1ded4 0
ecc56b1e 0
7bb8dec9 0
af85516d 0
5c77a6e0 0
```

出力 (5)（各試験の行はジョブのログに複数回出る。先頭の数は回数。ignore の理由の文は省く）:

```text
$ git merge-base --is-ancestor 5c77a6e0 da409c92; echo "exit=$?"
exit=0
$ gh run view 52001466026 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
da409c92cb7be625446cfe9ad54b5e008c7475fa
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view --job 160789327543 --log | grep -oE 'backend_metal::(wgsl_input_tests|imp::device_tests::wgsl_(input|dispatch))::[a-z_0-9]+ \.\.\. (ok|ignored)' | sort | uniq -c
      10 backend_metal::imp::device_tests::wgsl_dispatch::checked_creation_ignores_the_declarations_of_unused_slots ... ignored
      10 backend_metal::imp::device_tests::wgsl_dispatch::every_creation_runs_the_translated_msl_with_safe_math ... ignored
      10 backend_metal::imp::device_tests::wgsl_dispatch::unused_slots_are_not_encoded_and_their_buffers_are_kept_until_completion ... ignored
      10 backend_metal::imp::device_tests::wgsl_dispatch::wgsl_dispatch_arguments_are_rejected_before_they_are_recorded ... ignored
      10 backend_metal::imp::device_tests::wgsl_input::a_rejection_of_the_translated_msl_is_prefixed ... ignored
      10 backend_metal::imp::device_tests::wgsl_input::wgsl_diagnostics_compile_nothing ... ignored
      10 backend_metal::imp::device_tests::wgsl_input::wgsl_that_stops_before_compilation_changes_nothing ... ignored
      10 backend_metal::wgsl_input_tests::a_buffer_type_without_a_layout_is_rejected_before_the_translation ... ok
      10 backend_metal::wgsl_input_tests::a_constant_on_a_buffer_slot_of_the_wgsl_source_is_rejected ... ok
      10 backend_metal::wgsl_input_tests::a_missing_binding_an_offset_past_the_end_and_a_zero_alignment_are_rejected ... ok
      10 backend_metal::wgsl_input_tests::a_translation_failure_carries_only_the_returned_phrase ... ok
      10 backend_metal::wgsl_input_tests::a_uniform_buffer_is_unsupported ... ok
      10 backend_metal::wgsl_input_tests::accepted_wgsl_reaches_the_body_as_msl_with_safe_math ... ok
      10 backend_metal::wgsl_input_tests::only_rejections_of_the_translated_source_are_prefixed ... ok
      10 backend_metal::wgsl_input_tests::only_the_declarations_of_used_slots_are_compared_with_the_kernel ... ok
      10 backend_metal::wgsl_input_tests::only_wgsl_carries_the_dispatch_facts_with_the_slots_in_ascending_order ... ok
      10 backend_metal::wgsl_input_tests::other_inputs_are_passed_through_with_a_translator ... ok
      10 backend_metal::wgsl_input_tests::the_bound_range_is_compared_with_the_size_and_alignment_of_the_wgsl_type ... ok
      10 backend_metal::wgsl_input_tests::the_earlier_dispatch_check_wins ... ok
      10 backend_metal::wgsl_input_tests::the_earlier_stage_wins ... ok
      10 backend_metal::wgsl_input_tests::threadgroup_memory_is_rejected_even_when_empty ... ok
      10 backend_metal::wgsl_input_tests::threads_that_differ_from_the_workgroup_size_are_rejected ... ok
      10 backend_metal::wgsl_input_tests::unused_slots_are_not_passed_but_their_buffers_stay_in_use ... ok
      10 backend_metal::wgsl_input_tests::wgsl_that_fails_validation_is_neither_translated_nor_created ... ok
      10 backend_metal::wgsl_input_tests::without_a_translator_the_wgsl_input_is_passed_through_unread ... ok
```
