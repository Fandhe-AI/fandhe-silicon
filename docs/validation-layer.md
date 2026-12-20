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
- 層が実装する trait は `MemoryOps`・`CommandQueue`・`QuerySetOps`。どの method も、既定の本体を持つ物を含めて中の同じ method を 1 回呼ぶ
- 用途は `allocate` が `Ok` を返した時に層が覚え、`free` で外す。判定には `BufferHandle::usage()` を使わず、層が覚えた用途で決める
- 食い違えば中を呼ばず、`ValidationFailed("<操作の名前>: …")` を返す。複数の引数は並びの順に照らし、最初の 1 件で返す。層が作った `Err` は呼んだスレッドの開いた範囲へ 1 回写す

| 操作 | 照らす引数 | 要る用途 |
| ---- | ---------- | -------- |
| `upload` | `dst` | `UPLOAD` |
| `download_blocking`・`download_async` | `src` | `DOWNLOAD` |
| `copy_buffer_to_buffer` | `src`、`dst` の順 | `DOWNLOAD`、`UPLOAD` |
| `dispatch`・`dispatch_ex`・`dispatch_checked` | `bindings` の各 `buffer` | `STORAGE` |
| `resolve_query_set` | `destination` | `QUERY_RESOLVE` |

- `download_async` は、食い違えば呼び出しの中で callback へ `Err(ValidationFailed)` を 1 回渡す。範囲へは写さない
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

- `import_memory` は中が `Ok` を返した時に、渡された用途を返ってきた handle の用途として覚える。`Err` のときは覚えない
- 中の口が途中で無くなると、`Result` を返す操作は `Unsupported` を返し、範囲へ 1 回写す。`create_render_encoder`・`create_render_encoder_with_depth` は拒否つきの記録先（世代は中の世代、識別子と device の識別子は 0）を返し、`Unsupported` を範囲へ 1 回写す。`destroy_offscreen_target` は何もしない
- 用途を照らす操作は、メモリ・キュー・問合せの組と合わせて全部で 17 になる（`download_blocking` は feature `native-blocking-wait`、`export_memory` は `ext-interop`、描画の 8 操作は `graphics` の裏）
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
