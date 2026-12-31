# device を包む検証の層（TASK-1563）

`Device` を包む型 `ValidationLayer` と、それを有効にする feature `api-validation` の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- 型: `crates/core/src/validation_layer.rs`。公開のパスは `fandhe_silicon_core::validation_layer::ValidationLayer`（feature `api-validation` の裏）
- 受け口の module `validation` とは別。呼び手が明示に包んだときだけ働く
- 契約の crate の同名の feature は core の同名の feature へ転送する。`default` にも本番の組にも入れない

## 型と関数（骨組みの段）

- 骨組みの段の時点で持つ欄は中の `Box<dyn Device>` が 1 つだけ（用途の表・wrap 時の世代・ロストの観測の欄は次の節で足した）。型引数は無く、`Debug` と `Drop` は実装しない。外から構造体式では作れない（`compile_fail,E0451` の doctest）
- `new(Box<dyn Device>)`・`into_inner(self) -> Box<dyn Device>`・`inner(&self) -> &dyn Device`
- `Capabilities` と `Device` の全 method を、既定の本体を持つ method も含めて中の同じ method へ渡す。`memory()`・`queue()`・`query_sets()`・`external_interop()`・`graphics()` も、この段では中の値をそのまま返す
- `destroy` は中の `destroy` を 1 回呼ぶ
- この段（骨組みの時点）は用途の検査をしない。層は安全の検査の代わりにならず、中の device の常時の検査がそのまま働く

## メモリとキューの操作の検査

この節は、骨組みの段の節の `memory()`・`queue()`・`query_sets()` の記述より後の動きを示す。

- `memory()`・`queue()` は層自身を返し、`query_sets()` は中が `Some` のとき層自身を返す。`external_interop()`・`graphics()` は中の値のまま
- `create_queue` は、中の device が返した追加の queue を層に通して返す。追加の queue の操作も、既定の queue と同じ用途の検査を通る（TASK-326 のポインタ。`crates/core/tests/added_queue.rs`）
- 層が実装する trait は `MemoryOps`・`CommandQueue`・`QuerySetOps`。どの method も、既定の本体を持つ物を含めて中の同じ method を 1 回呼ぶ
- 用途は `allocate` が `Ok` を返した時に層が覚え、`free` で外す。判定には `BufferHandle::usage()` を使わず、層が覚えた用途で決める
- 食い違えば中を呼ばず、`ValidationFailed("<操作の名前>: …")` を返す。複数の引数は並びの順に照らし、最初の 1 件で返す。層が作った `Err` は呼んだスレッドの開いた範囲へ 1 回写す

| 操作 | 照らす引数 | 要る用途 |
| ---- | ---------- | -------- |
| `upload`・`write_buffer_with` | `dst` | `UPLOAD` |
| `download_blocking`・`download_async` | `src` | `DOWNLOAD` |
| `map_async` | `buffer` | 読み出しは `MAP_READ`、書き込みは `MAP_WRITE` |
| `copy_buffer_to_buffer` | `src`、`dst` の順 | `DOWNLOAD`、`UPLOAD` |
| `dispatch`・`dispatch_ex`・`dispatch_with_attributes`・`dispatch_threads_ex`・`dispatch_with_options`・`dispatch_checked`・`dispatch_checked_with_options`・`check_bindings` | `bindings` の各 `buffer` | `STORAGE` |
| `dispatch_prechecked`・`dispatch_prechecked_with_options` | 組の `bindings()` の各 `buffer` | `STORAGE` |
| `dispatch_indirect_ex` | `bindings` の各 `buffer`、続けて `indirect` | `STORAGE`、`INDIRECT` |
| `resolve_query_set` | `destination` | `QUERY_RESOLVE` |

- `download_async`・`map_async` は、食い違えば呼び出しの中で callback へ `Err(ValidationFailed)` を 1 回渡す。範囲へは写さない
- 層が用途を覚えていない handle（包む前に作った物・`free` の後の物・別の番号の物）は照らさず中へ渡す。`clear_buffer` は用途に依らず中へ渡す
- 検査を飛ばして中へ渡す状態がある。中の `generation()` が包んだ時の値と違うとき、または中が返した `DeviceLost` の世代がその時の中の世代と同じだったときで、後者は覚えたら戻さない。この状態では用途を照らさず、どの操作も中へそのまま渡す。他の世代の `DeviceLost` では飛ばさない
- 中の口が途中で無くなると、`query_sets()` の操作は `Unsupported` を返す
- 範囲・整列・device の一致・handle の生存は照らさない。中の device の検査がそのまま働く

## 描画と相互運用の操作の検査

この節は、前の節の `external_interop()`・`graphics()` の記述より後の動きを示す。

- `external_interop()`・`graphics()` は、中が `Some` のとき層自身を返す。層が実装する trait は `ExternalInterop`（feature `ext-interop`）と `GraphicsOps`（feature `graphics`）で、どの method も中の同じ method を 1 回呼ぶ
- 用途を照らす操作は、前の節と同じ形で、食い違えば中を呼ばず `ValidationFailed("<操作の名前>: …")` を返す。記録先（`RenderEncoder`・`CommandEncoder`）には何もしないので、拒否の直後に同じ記録先で正しい呼び出しができる

| 操作 | 照らす引数 | 要る用途 |
| ---- | ---------- | -------- |
| `draw`・`draw_ex`・`set_vertex_buffer` | 頂点のバッファ | `VERTEX` |
| `set_index_buffer` | `buffer` | `INDEX` |
| `draw_mesh_tasks_indirect`・`multi_draw_mesh_tasks_indirect` | `indirect` | `INDIRECT` |
| `multi_draw_mesh_tasks_indirect_count` | `indirect`、`count_buffer` の順 | どちらも `INDIRECT` |
| `copy_target_to_buffer` | `dst` | `UPLOAD` |
| `export_memory` | `buffer` | `EXPORTABLE` |
| `export_memory_dma_buf`（unix） | `buffer` | `EXPORTABLE_DMA_BUF` |
| `export_memory_shareable`（unix） | `buffer` | `EXPORTABLE` |

- `import_memory` は中が `Ok` を返した時に、渡された用途を返ってきた handle の用途として覚える。`Err` のときは覚えない
- 中の口が途中で無くなると、`Result` を返す操作は `Unsupported` を返し、範囲へ 1 回写す。`create_render_encoder`・`create_render_encoder_with_depth` は拒否つきの記録先（世代は中の世代、識別子と device の識別子は 0）を返し、`Unsupported` を範囲へ 1 回写す。`destroy_offscreen_target` は何もしない
- 用途を照らす操作は、メモリ・キュー・問合せの組と合わせて全部で 27 になる（unix では 29。`download_blocking` は feature `native-blocking-wait`、`export_memory` は `ext-interop`、`export_memory_dma_buf`・`export_memory_shareable` は `ext-interop` かつ unix、描画の 8 操作は `graphics` の裏）
- 足した試験: `validation_layer_forward` の `interop_and_graphics_ports_that_disappear_return_unsupported`・`render_encoders_are_rejected_when_the_graphics_port_disappears`、`validation_layer_checks` の `render_and_interop_operations_*`・`a_rejected_call_leaves_the_recorders_usable`・`the_indirect_count_operation_checks_the_arguments_then_the_count_buffer`・`an_imported_buffer_*`・`every_checked_operation_is_listed_once`

## 層の有無とロストの順の試験

- 試験用の device へ同じ呼び出しの列を層なしと層つきで流し、結果の値が同じになる: 確保・`upload`・`download_async` で取り出した中身・問合せの組の作成と解決・投入と `poll`・`free`・`free` の後の handle への `upload`（`correct_calls_return_the_same_values`）。試験用の device が提供しない `copy_buffer_to_buffer`・`clear_buffer`・`Occlusion` の問合せの組・`dispatch_ex` の `Unsupported` も同じ（`unsupported_calls_return_the_same_errors`）
- 申告していない用途への `upload` は、層なしでは通って中身が変わり、層つきでは `ValidationFailed` で中身が変わらない（`misuse_is_caught_only_with_the_layer`）
- 用途も範囲も食い違う `upload` は、層なしで `InvalidArgument`、層つきで `ValidationFailed` になる。層の検査が先に当たる（`layer_is_checked_before_the_always_on_checks`）
- 層が作った `Err` は、開いた範囲へ 1 件入る。範囲が無いときは、捕捉されなかったエラーの保持にも登録した受け口の関数にも届かない（`scope_receives_the_error_once`）
- ロストの順（`validation_layer_checks`）: 中の世代が進んでロストした後の食い違う呼び出しは、中へ渡って `DeviceLost` が返る（`lost_device_with_a_new_generation_goes_to_the_inner_device`）。世代が同じままのロストは、今の世代と同じ `DeviceLost` を 1 回返した後から中へ渡り、違う世代の `DeviceLost` は覚えず、ロストが解けても戻らない（`lost_device_with_the_same_generation_is_remembered`）

## feature の扱い

| 場所 | 内容 |
| ---- | ---- |
| `crates/core/Cargo.toml` | `api-validation = []` |
| `crates/contract/Cargo.toml` | `api-validation = ["fandhe-silicon-core/api-validation"]` |
| `crates/contract/tests/feature_default_scope.rs` | テスト・診断専用の 5 つ目として、`default` と本番の組の含意に入らないことを検査する |
| `scripts/upper-layer-check.sh` | 測定のビルドで有効になってはいけない feature の一覧に入れる |
| `scripts/build-profiles.sh` | native の組と wasm32 の組に 1 行ずつ足す |

## 試験

- `validation_layer_forward`（`crates/core/tests/validation_layer_forward.rs`）: trait のソースから method の名前を取り出し、層の `impl` に宣言の数だけあり中の同じ method を呼ぶこと、口の有無・識別の値・能力の値が包む前と同じこと、`destroy` が中へ 1 回届くこと、`inner()`・`into_inner()` の返す device から元の型が引けること。3 つの trait の転送・値・中の `Err` が変わらないことも同じ試験で確かめる
- `validation_layer_checks`（`crates/core/tests/validation_layer_checks.rs`）: 表の操作ごとに、用途が足りない handle で `ValidationFailed` と中の呼び出し 0 回、足りる handle で中の呼び出し 1 回、`download_async` の callback、表に無い handle の素通し、層が覚えた用途が判定を決めること、検査を飛ばす 2 つの状態（ロストの観測後・世代の変化後）で中へ渡すこと、他の世代のロストでは飛ばさないこと

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features api-validation
cargo test -p fandhe-silicon-core --features api-validation --doc validation_layer
cargo check -p fandhe-silicon-core --target wasm32-unknown-unknown --features api-validation
cargo test -p fandhe-silicon-contract --test feature_default_scope
make upper-layer-check
make build-profiles
```

## 完了の条件の確かめ（8/8）

引く対象は、2/8 の squash `97a4136f3771a10cb9928379a3be48e004433c14`、3/8 の squash `0e59b3d3fc832371a6159d594d678d85e284c6eb`、4/8 の squash `c9e6814cad07ec8cab26b4fd88a58cf822466679`、5/8 の squash `3106c06dbf92eeb995e800903ad64da6e1fdf5fc`。件数は `git grep` の出力の行数と `cargo test` の出力の件数。

### 名前の所在

型は `git grep -nE '^ *pub struct ValidationLayer\b'`、関数は `crates/core/src/validation_layer.rs` を `'^ *pub fn <名前>\b'` で、試験は `'^ *#\[test\]'` の行数で引いた。いずれも各 1 件か、次の表の件数。

| 種別 | コミット | ファイル | 名前 | 件数 |
| ---- | -------- | -------- | ---- | ---- |
| 型 | 2/8 | `crates/core/src/validation_layer.rs` | `ValidationLayer` | 1 |
| 関数 | 2/8 | 同上 | `new`・`into_inner`・`inner` | 各 1 |
| 試験 | 2/8（3/8・4/8 が追加） | `crates/core/tests/validation_layer_forward.rs` | `#[test]` の行 | 12 |
| 試験 | 3/8（4/8・5/8 が追加） | `crates/core/tests/validation_layer_checks.rs` | `#[test]` の行 | 22 |
| 試験 | 5/8 | `crates/core/tests/validation_layer_stub.rs` | `#[test]` の行 | 4 |

検査の実装は 3/8 が `crates/core/src/validation_layer/ops.rs`、4/8 が `crates/core/src/validation_layer/graphics.rs` に置いた。

### 試験の件数

| コマンド（`-p fandhe-silicon-core`） | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `--all-features --test validation_layer_forward` | 12 | 0 | 0 |
| `--all-features --test validation_layer_checks` | 22 | 0 | 0 |
| `--all-features --test validation_layer_stub` | 4 | 0 | 0 |
| `--all-features --doc validation_layer` | 2（通常 1 + `compile_fail` 1） | 0 | 0 |
| `--features api-validation --test validation_layer_forward` | 10 | 0 | 0 |
| `--features api-validation --test validation_layer_checks` | 16 | 0 | 0 |
| `--features api-validation --doc validation_layer` | 2（通常 1 + `compile_fail` 1） | 0 | 0 |
| `-p fandhe-silicon-contract --test feature_default_scope` | 21 | 0 | 0 |

`--features api-validation` だけでは、`validation_layer_stub` は `required-features` に `test-support` が入っているため対象から外れ、cargo がその旨のエラーで終える。

### 検査の結果

`make upper-layer-check` と `make core-deps-check` の終了コードはどちらも 0。最後の行はそれぞれ `ok: 21 .rs file(s) and 3 direct dependenc(ies) checked, …`、`ok: common crate dependencies match the expected set …` で始まる。

### 既定の feature

`crates/core/Cargo.toml` と `crates/contract/Cargo.toml` の `default` の行、`scripts/build-profiles.sh` の `# spec BUILD-1`〜`BUILD-4` の行（8 行）は、2/8 の直前と今で同じ。契約の crate の `default` は `["contract-core", "cpu-isa", "cpu-ops"]`。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、3 つの試験ファイルと `crates/core/src/validation_layer*` のどれも 0。

### 依存と unsafe の差

各段の squash そのものの差（`c^..c`）で測った。`crates/*/Cargo.toml` に足したのは `[features]` の項目と `[[test]]` の項目だけで、依存の行ではない。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/8 | `97a4136f` | 0 行 | 0 | 0 |
| 3/8 | `0e59b3d3` | 0 行 | 0 | 0 |
| 4/8 | `c9e6814c` | 0 行 | 0 | 0 |
| 5/8 | `3106c06d` | 0 行 | 0 | 0 |

### CI の run

5/8 自身の push の run は cancelled。5/8 を祖先に持つ次の push の run は次のとおり。

| 項目 | 値 |
| ---- | -- |
| 5/8 を祖先に持つ main の push の run | `50626791565` |
| run の head | `18212293aefd8c3b3e1d467f6494aeeea73e810b` |
| 結論 | success |

## Metal の device での確かめ（TASK-1564）

### 置き場

試験は `crates/contract/src/metal_validation_layer_device_tests.rs` にある。`crates/contract/src/lib.rs` の門は `#[cfg(all(test, feature = "backend-metal", feature = "api-validation"))]`。device の要る試験は `#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))] mod device` にあり、すべて `#[ignore]` 付き。純粋な部品 `outcome`・`variant_name` とその試験 `pure_tests` は、どの OS でも流れる。

### 試験

同じ呼び出しの列を層なしの device と `ValidationLayer` で包んだ device に流して比べる。比べる行は、成否・`Err` の種類・読み戻したバイト列だけで、handle・識別子・トークンの数値と `Err` の文言は落とす。

| 試験 | 比べるもの |
| ---- | ---------- |
| `outcome_keeps_the_variant_and_bytes_and_drops_ids_and_messages`（純粋） | `Err` の種類とバイト列を残し、識別子と文言を落とすこと |
| `correct_memory_calls_return_the_same_values_with_and_without_the_layer` | 確保・書き込み・読み戻しの正しい列の行が、層の有無で一致すること |
| `memory_misuse_is_rejected_before_the_inner_device` | 用途の足りない書き込み・読み戻しが、層つきは `ValidationFailed`、層なしは `InvalidArgument` で拒まれ、中身が変わらないこと |
| `layer_is_checked_before_the_always_on_checks_on_the_device` | 用途も範囲も合わない書き込みが、層つきでは層の拒否（`ValidationFailed`）になること |
| `correct_dispatch_returns_the_same_output_with_and_without_the_layer` | パイプラインの作成から投入・待ち・読み戻しまでの行と出力が、層の有無で一致すること |
| `dispatch_misuse_is_rejected_and_the_encoder_stays_usable` | `STORAGE` の無い出力を束ねた投入が拒まれ、同じ記録先へ正しい投入を足して出力が期待どおりになること。拒まれた出力は変わらないこと |
| `query_resolve_misuse_is_rejected_before_the_inner_device` | `QUERY_RESOLVE` の無い出力への解決が拒まれ、正しい解決の結果が層の有無で一致すること |
| `the_layer_error_enters_the_open_scope_once_on_the_device` | 層の拒否が、開いている `Validation` の scope に 1 回だけ入り、pop 後の次の scope は空であること |

### 流し方

純粋な部品の試験は、次のコマンドで流れる。Linux では passed 1・ignored 0。

```sh
cargo test -p fandhe-silicon-contract --lib --features backend-metal,api-validation,native-blocking-wait metal_validation_layer
```

device の要る試験は、同じコマンドに `-- --ignored` を付けたものを、Metal の device がある macOS の回でだけ流す。結果は書かない。

### 完了の条件の確かめ（4/4）

引く先は 2/4 の squash `ac62131cb3cb038510915b58c50bdd4d6c51937f`（#22672）と、3/4 の squash `0bca61addc4ea712a5919fdcfaacff1eb40ea03c`（#22675）。

- 試験の名前を `git grep -c "fn <名前>" -- crates` で 1 つずつ引いた件数は、上の 8 つともすべて 1
- 行頭の `#[ignore` の属性（`grep -cE '^\s*#\[ignore'`）は、試験のファイルに 7。段ごとの増えた行（`git diff -U0 <c>^ <c> -- crates | grep -cE '^\+\s*#\[ignore'`）は 2/4 が 3、3/4 が 4。理由の字句は全部 `"touches the Metal device; run only in a dedicated device session"`
- 各 squash の `crates` の変更行のうち `unsafe` を含む行は 0
- 各 squash のルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml` と `crates/contract/Cargo.toml` の差は 0 行。変更は 2/4 が `lib.rs` の 4 行と試験のファイルの 366 行、3/4 が試験のファイルの 261 行

| 項目 | 値 |
| ---- | -- |
| 3/4 自身の push の main の run | `50658637254` |
| run の head | `0bca61addc4ea712a5919fdcfaacff1eb40ea03c` |
| 結論 | success |

## CUDA の device での確かめ（TASK-1566）

### 置き場

試験は `crates/contract/src/cuda_validation_layer_device_tests.rs` にある。`crates/contract/src/lib.rs` の門は `#[cfg(all(test, feature = "backend-cuda", feature = "native-blocking-wait", feature = "test-support", feature = "api-validation", not(target_arch = "wasm32")))]`。`mod device` に内側の `cfg` は無く、device の要る試験 7 本はすべて `#[ignore]` 付き。純粋な部品 `outcome`・`variant_name` と試験 `pure_tests` は、この門を満たすビルドで流れる。

### 試験

同じ呼び出しの列を層なしの device と `ValidationLayer` で包んだ device に流して比べる。比べる行は、成否・`Err` の種類・読み戻したバイト列（`download_async` は callback を含む）で、handle・識別子・トークンの数値と `Err` の文言は落とす。

| 試験 | 比べるもの |
| ---- | ---------- |
| `outcome_keeps_the_variant_and_bytes_and_drops_ids_and_messages`（純粋） | `Err` の種類とバイト列を残し、識別子と文言を落とすこと |
| `correct_memory_calls_return_the_same_values_with_and_without_the_layer` | 確保・書き込み・読み戻し・コピー・クリア・投入・待ちの行が、層の有無で一致すること |
| `memory_misuse_is_rejected_before_the_inner_device` | 用途の足りない書き込み・読み戻し・コピーが、層つきは `ValidationFailed`、層なしは `InvalidArgument` で拒まれること。解放後の handle への書き込みは層が照らさず中へ渡し、層の有無で同じ `Err` の種類になること |
| `layer_is_checked_before_the_always_on_checks_on_the_device` | 用途も範囲も合わない書き込みが、層つきでは `ValidationFailed` になること |
| `correct_dispatch_returns_the_same_output_with_and_without_the_layer` | パイプラインの作成から投入・待ち・読み戻しまでの行と出力が、層の有無で一致すること |
| `dispatch_misuse_is_rejected_and_the_encoder_stays_usable` | `STORAGE` の無い出力を束ねた投入が拒まれ、同じ記録先への正しい投入の出力が期待どおりになること |
| `query_resolve_misuse_is_rejected_before_the_inner_device` | `QUERY_RESOLVE` の無い出力への解決が拒まれ、正しい解決の行が層の有無で一致すること |
| `the_layer_error_enters_the_open_scope_once_on_the_device` | 層の拒否が開いている `Validation` の scope に 1 回だけ入り、次の scope は空であること |

### 流し方

純粋な部品の試験は次のコマンドで流れる。Linux では passed 1・ignored 7。

```sh
cargo test -p fandhe-silicon-contract --lib --features backend-cuda,api-validation,native-blocking-wait,test-support cuda_validation_layer
```

device の要る試験は、同じコマンドに `-- --ignored` を付けて、CUDA の device がある回でだけ流す。結果は書かない。

### 完了の条件の確かめ（4/4）

対象は 2/4 の squash `5deffcb7cce9205455badd65274da131b1248673`（#22683）と、3/4 の squash `a88b80677e4baff78fe6ea17fbba26daf75a1b04`（#22701）。

- 試験の名前を `git grep -c "fn <名前>" -- crates/contract/src/cuda_validation_layer_device_tests.rs` で 1 つずつ引いた件数は、上の 8 つともすべて 1
- 行頭の `#[ignore` の属性（`grep -cE '^\s*#\[ignore'`）は、試験のファイルに 7。各 squash の差で増えた行は 2/4 が 3、3/4 が 4。理由の字句は全部 `"requires a CUDA device"`
- 各 squash の `crates` の変更行で `unsafe` を含む行は 0
- 各 squash のルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml` と `crates/contract/Cargo.toml` の差は 0 行。変更は 2/4 が `lib.rs` 11 行・試験のファイル 367 行、3/4 が試験のファイルの追加 252 行・削除 2 行（`//!`）

| 項目 | 値 |
| ---- | -- |
| 3/4 自身の push の main の run | `50766805307` |
| run の head | `a88b80677e4baff78fe6ea17fbba26daf75a1b04` |
| 結論 | success |
