# Metal の背後実装の描画の記録（TASK-844）の所在と本リポの現状

Metal の背後実装が、描画の受け付けで使う照らす順と値の検査の部品（device にも Metal の API にも触れない純粋な関数）と、`draw_ex` の記録を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-844。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 頂点バッファの index | `crates/contract/src/backend_metal.rs` の `DRAW_VERTEX_BUFFER_INDEX`（値は 0） | 同ファイル |
| 定数の検査 | 同ファイルの `check_draw_constants(op, &[(slot, 長さ)])` | 下の「確かめ方」 |
| 頂点数の範囲の照らし | 同ファイルの `check_draw_vertex_range(op, 頂点数, 確保時の長さ)` | 試験 `vertex_range_accepts_up_to_the_buffer_length_and_rejects_beyond` |
| slots と使う slot の照らし | 同ファイルの `check_draw_layout(op, slots, 定数の slot の列)` | 下の「描画の slots の照らしの部品」 |
| 画素の形式の照らし | 同ファイルの `check_attachment_formats` | 下の「確かめ方」 |
| 照らす順 | 同ファイルの `draw_request` | 下の「確かめ方」 |
| 試験の module | `backend_metal::render_draw_tests`（device に触らない） | 下の「確かめ方」 |

部品は feature `graphics` の下にあり、`backend-metal` を有効にすればどの OS でも試験が流れる。

## 照らす部品

### `draw_request`

| 段 | 内容 | 当たったときの返し |
| -- | ---- | ------------------ |
| 1 | `check_not_lost` | その `Err` |
| 2 | `handle_device_ids`（記録先・パイプライン・頂点バッファの順）を自 device の識別子と比べる | `DeviceMismatch` |
| 3 | `rejected` が `Some` | その値の複製 |
| 4 | `lookup` | その `Err` |
| 5 | `check_values` | その `Err` |

先に当たった拒否の後の関数は呼ばない。全部通れば `lookup` の値を返す。

### `check_draw_constants`

引数の順に 1 件ずつ、次の順に当てて最初の原因だけを `InvalidArgument` で返す。文は `{op}: ` で始まる。

1. slot が `MAX_DISPATCH_SLOT`（30）を超える
2. slot が `DRAW_VERTEX_BUFFER_INDEX` と同じ
3. 前の件と同じ slot
4. 長さが 0
5. 長さが `MAX_CONSTANT_BYTES`（4096）を超える

全件の後に `check_constant_total` で合計を照らす（桁あふれを含む）。

### `check_attachment_formats`

色が違う、深度の有無が違う（2 通り）、両方に深度があり形式が違う、の順に当て、最初の原因だけを `InvalidArgument` で返す。文は `{op}: ` で始まる。

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_draw_tests
```

| 試験 | 内容 |
| ---- | ---- |
| `constants_accept_boundary_values` | 空の列・slot 30・長さ 4096・合計 4096 が通る |
| `constants_reject_each_cause` | 原因ごとの拒否（slot 31・slot 0・重複・長さ 0・4097・合計 4097） |
| `constants_report_the_first_cause` | 複数に当たるとき上の順の最初の原因 |
| `constants_messages_start_with_the_operation_name` | `draw`・`draw_ex` の 2 通りで文が `{op}: ` で始まる |
| `formats_accept_matching_pairs` | 深度なし・ありの一致が通る |
| `formats_reject_each_cause` | 色・深度の有無（2 通り）・深度の形式の拒否 |
| `formats_report_color_first` | 色と深度が違うとき色の原因 |
| `request_stops_at_lost` | ロストでほかの関数を呼ばない |
| `request_stops_at_device_mismatch` | 3 つの位置と複数の位置で `DeviceMismatch`、後の関数を呼ばない |
| `request_returns_the_rejected_value` | `rejected` の複製を返し `lookup`・`check_values` を呼ばない |
| `request_stops_at_lookup_error` | `lookup` の `Err` の後に `check_values` を呼ばない |
| `request_returns_the_value_check_error` | `check_values` の `Err` を返す |
| `request_returns_the_looked_up_value` | 全部通れば `lookup` の値 |
| `request_checks_lost_before_rejected` | ロストと `rejected` が同時ならロストが先 |

## `draw_ex` の記録（2/6）

`crates/contract/src/backend_metal.rs` の `MetalDevice::record_draw` が `draw_ex` の本体で、`draw_ex` は操作の名前 `draw_ex` を渡して呼ぶだけ。`submit_render` は、製品のビルドでは `Unsupported` を返し、契約の crate の単体試験のビルドだけが投入する。

照らす順は上の `draw_request` のとおり。表を引くときは、記録先の表・描画のパイプラインの表・バッファの表の順に、値を複製してから錠を放す（2 つの錠を同時に持たない）。表に無いときは、文が `{op}: ` で始まり、`RenderEncoder`・`PipelineHandle`・`BufferHandle` のどれかを含む `InvalidArgument` を返す。compute のパイプラインは描画のパイプラインの表に無いので拒まれる。値の検査は `check_draw_constants`・`check_draw_layout`（描画のパイプラインの `slots` と、頂点バッファの slot 0 と渡した定数の slot の照らし）・`check_draw_vertex_range`（頂点数 × 4 バイトが頂点バッファの確保時の長さ `allocation_len` に収まること。超過・桁あふれは `InvalidArgument`）と `check_attachment_formats` を順に当て、続けて描画のパイプラインが持つ能力要求を `check_requirements` で device の能力に照らす。

通ったら、記録先の表の錠を持つ間に、次を順に記録して `Ok(())` を返す。

1. `setRenderPipelineState`
2. 頂点バッファを index `DRAW_VERTEX_BUFFER_INDEX`・offset 0 で束縛
3. 定数ごとに、呼び出しの時点の値を slot の index へ束縛（定数が空なら何もしない）
4. 三角形・開始頂点 0・頂点数 `vertex_count` の描画 1 回

頂点数は `check_draw_vertex_range` で頂点バッファの確保時の長さ（`allocation_len`）に照らし済みで、そのまま渡す。拒否した呼び出しは何も記録せず、記録先は続けて使える。記録先は束縛したバッファとパイプライン状態を、同じ物を重ねずに保持する。記録の操作は command buffer を commit しない。`submit_render` は、製品のビルドでは `Unsupported` を返し、単体試験のビルドだけが記録した描画を投入する。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --test backend_metal_no_recording --test backend_metal_unsafe_count
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --no-default-features --features backend-metal,graphics -- -D warnings
```

## `draw` の記録（3/6）

`MetalDevice::draw` は、操作の名前 `draw` と空の定数で `record_draw` を呼ぶだけで、`draw_ex` と同じ本体を通る。照らす順・値の検査（`check_draw_constants`・`check_draw_layout`・`check_draw_vertex_range`・`check_attachment_formats`・`check_requirements`）は `draw_ex` と同じで、拒否の文は `draw: ` で始まる。`draw` は定数を渡さないので使う slot は 0 だけで、`slots` が `[0]` 以外のパイプラインは `check_draw_layout` で拒まれる。定数を束縛しない以外の記録も `draw_ex` と同じ。記録の操作は command buffer を commit しない。`submit_render` は、製品のビルドでは `Unsupported` を返し、単体試験のビルドだけが記録した描画を投入する。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_draw_tests
cargo test -p fandhe-silicon-contract --test backend_metal_no_recording --test backend_metal_unsafe_count
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --no-default-features --features backend-metal,graphics -- -D warnings
```

## device の要る試験（4/6）

`backend_metal::render_draw_device_tests` が、`draw`・`draw_ex` の記録を Metal の device の上で確かめる。どの試験も `#[ignore]` 付きで、device の要らない `make verify` では流れない。

### 読み出しの口

`MetalDevice::recorded_draws` は試験専用（`#[cfg(test)]`）で、製品のビルドには無い。記録先が記録した描画の引数（頂点数・頂点バッファの index と offset・呼んだ時点で複製した定数の (slot, bytes)）を、呼んだ順に返す。呼んだ引数の記録で、Metal が受けた状態の読み戻しではない。拒否の値を持つ記録先・別の device の記録先・表に無い記録先では `None` を返す。

### 試験

| 試験 | 内容 |
| ---- | ---- |
| `draw_ex_records_one_triangle_draw_with_a_vertex_buffer_and_a_constant` | `slots: [0, 1]` のパイプラインで、深度なしで、頂点数 3・index 0・offset 0・定数 1 件が記録される |
| `draw_ex_with_depth_records_on_a_depth_recording` | `slots: [0, 1]` の深度つきのパイプラインと記録先で 1 件記録される |
| `draw_records_with_no_constants` | `slots: [0]` のパイプラインで、`draw` と空の定数の `draw_ex` で、定数が空の記録になる |
| `repeated_draws_are_recorded_in_order` | `slots: [0, 1]`（定数あり）と `[0]`（定数なし）のパイプラインを呼び分け、同じ記録先への 8 回が呼んだ順に並び、束縛したバッファとパイプラインが重ならない |
| `constants_are_copied_at_the_call` | 呼んだ後に呼び出し側の定数を書き換えても記録が変わらない |
| `draws_after_a_loss_return_device_lost` | ロストの後は有効な記録先も拒否の値を持つ記録先も `DeviceLost`、件数は増えない |
| `foreign_handles_are_rejected_with_device_mismatch` | 別の device の記録先・パイプライン・頂点バッファが `DeviceMismatch`、その後も記録できる |
| `a_rejected_recording_returns_its_value` | 拒否の値を持つ記録先は、その値をそのまま返す |
| `unknown_handles_are_rejected_with_the_operation_name_and_kind` | 解放したバッファ・表に無いパイプライン・compute のパイプライン・表に無い記録先が、操作の名前で始まり種類の名前を含む `InvalidArgument` |
| `invalid_constants_are_rejected` | slot 0・31・重複・空・4097 バイト・合計 4097 バイトの拒否（`draw_ex: ` で始まる）と、その後の記録 |
| `mismatched_formats_are_rejected` | 色の形式の違い・深度の有無の違い（2 通り）が、`draw`（`slots: [0]`）と `draw_ex`（`slots: [0, 1]`）の両方で、`format` を含む `InvalidArgument` になり、件数は増えない |
| `submit_render_completes_after_draws` | 単体試験のビルドでは、描画を記録した記録先の `submit_render` が投入の印を返し、`poll` が完了になる。投入しない記録先を持ったまま device を落としても落ちない |

拒否の試験は、拒否の後に正しい引数で続けて記録できることも照らす（ロストの行を除く）。

確かめ方（device の要らない形）:

```text
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_draw_tests
cargo test -p fandhe-silicon-contract --test backend_metal_no_recording --test backend_metal_unsafe_count
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --no-default-features --features backend-metal,graphics -- -D warnings
```

## 公開の口だけから呼ぶ契約テスト（5/6）

`crates/contract/tests/backend_metal_render_draw.rs`（`#![cfg(target_os = "macos")]`、features は `backend-metal,graphics,fault-injection`）は、`MetalDeviceProvider::request`・`Device::graphics()`・`Device::memory()`・`fault_hooks()` と `inject` だけを呼ぶ。`backend_metal` の中の型は使わない。どの試験も `#[ignore]` 付きで、device を使う。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `draw_ex_and_draw_record_on_a_color_recording` | `slots: [0, 1]` と `[0]` の 2 つのパイプラインと 1 つの記録先で、`draw_ex`（定数 1 個）と `draw`（定数なし）が `Ok(())` |
| `draw_ex_records_on_a_depth_recording` | 深度つきの組・`slots: [0]` のパイプライン・記録先で `draw_ex` が `Ok(())` |
| `rejected_inputs_leave_the_recording_usable` | 別の device の記録先・パイプライン・バッファは `DeviceMismatch`、解放したバッファと slot 0 の定数は `InvalidArgument`（`draw_ex: ` で始まる）。拒否の後の呼び出しは `Ok(())` |
| `draw_ex_after_a_simulated_loss_is_device_lost` | 模擬のロストの後の `draw_ex` は、その時点の世代の `DeviceLost` |
| `submit_render_returns_unsupported_after_draws` | 描画を記録した記録先でも `submit_render` は `Unsupported`。投入しない記録先を持ったまま device を落としても落ちない |

確かめ方（`--ignored` は付けない）:

```text
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_render_draw
```

macOS ではどの試験も ignored になり、Linux では `running 0 tests` になる。

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-844。ポインタのみ）。

時点のコミット: `af40f0ab`。

device の要る試験は `#[ignore]` 付きの名前と入力で引き、`--ignored` は付けていない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | `draw_ex` の記録 | device の要る試験 `draw_ex_records_one_triangle_draw_with_a_vertex_buffer_and_a_constant`（深度なし・512×512 の `Rgba8Unorm`・頂点数 3・slot 1 に 16 バイト）と `draw_ex_with_depth_records_on_a_depth_recording`（64×64 の `Rgba8Unorm` と `Depth32Float`・頂点数 6・slot 1 に 16 バイト）。契約テスト `draw_ex_and_draw_record_on_a_color_recording`・`draw_ex_records_on_a_depth_recording` | 名前は (1) と (2) の `git grep` で引く。どれも `#[ignore]` 付き |
| 2 | 頂点バッファの束縛 | 同上の 2 本の期待が頂点バッファの index 0・offset 0。`repeated_draws_are_recorded_in_order`（2 つのパイプラインと 2 つの頂点バッファを交互に 8 回。束縛したバッファとパイプラインがそれぞれ 2 件で重ならない）。頂点数の範囲は device に触れない `vertex_range_accepts_up_to_the_buffer_length_and_rejects_beyond`（頂点数 3 と長さ 12、頂点数 0 と長さ 0 が通り、頂点数 4 と長さ 15 が拒否される） | 名前は (1)。前者は `#[ignore]` 付き、後者は device に触れない |
| 3 | 定数の複製と束縛 | `constants_are_copied_at_the_call`（slot 1 に 16 バイトの 7 を渡し、呼んだ後に 9 で書き換えても記録は 7 のまま）。device に触れない `constants_accept_boundary_values`（空の列・slot 30・長さ 4096・合計 4096 が通る） | 名前は (1)。前者は `#[ignore]` 付き |
| 4 | `draw` の委譲と定数なし | `draw_records_with_no_constants`（`draw` の頂点数 3 と、空の定数の `draw_ex` の頂点数 4 が、どちらも定数が空の記録になる）。契約テストは同じ記録先に `draw_ex` と `draw` を続けて呼ぶ。device に触れない `constants_messages_start_with_the_operation_name`（`draw`・`draw_ex` の 2 通り） | 名前は (1)。前者は `#[ignore]` 付き |
| 5 | 拒否: ロスト | `draws_after_a_loss_return_device_lost`（有効な記録先と拒否の値を持つ記録先に `draw`・`draw_ex`。件数は 1 のまま）。契約テスト `draw_ex_after_a_simulated_loss_is_device_lost`。device に触れない `request_checks_lost_before_rejected` | 名前は (1) と (2)。前の 2 本は `#[ignore]` 付き |
| 6 | 拒否: device の取り違え | `foreign_handles_are_rejected_with_device_mismatch`（別の device の記録先・パイプライン・頂点バッファを 1 つずつ。`DeviceMismatch` の後も記録できる）。契約テスト `rejected_inputs_leave_the_recording_usable` | 名前は (1) と (2)。どちらも `#[ignore]` 付き |
| 7 | 拒否: 拒否の値を持つ記録先 | `a_rejected_recording_returns_its_value`（別の device の描画先で作った記録先に `draw`・`draw_ex`。どちらも `DeviceMismatch`、`recorded_draws` は `None`） | 名前は (1)。`#[ignore]` 付き |
| 8 | 拒否: 表に無い値 | `unknown_handles_are_rejected_with_the_operation_name_and_kind`（解放したバッファ・表に無いパイプライン・compute のパイプライン・表に無い記録先。文が `draw`・`draw_ex` で始まり `BufferHandle`・`PipelineHandle`・`RenderEncoder` を含む） | 名前は (1)。`#[ignore]` 付き |
| 9 | 拒否: 定数 | `invalid_constants_are_rejected`（slot 0・31・重複・長さ 0・4097 バイト・合計 4097 バイト。件数は増えない）。device に触れない `constants_reject_each_cause` | 名前は (1)。前者は `#[ignore]` 付き |
| 10 | 形式の照らし | `mismatched_formats_are_rejected`（64×64 の `Bgra8Unorm` の記録先に `Rgba8Unorm`（深度なし）のパイプライン、深度つきの記録先に深度なしのパイプライン、深度なしの記録先に深度つきのパイプライン。`draw`・`draw_ex` とも `InvalidArgument`）。device に触れない `formats_reject_each_cause` | 名前は (1)。前者は `#[ignore]` 付き |
| 11 | 記録した描画は投入されない | `submit_render_still_returns_unsupported_after_draws`。契約テスト `submit_render_returns_unsupported_after_draws` | 名前は (1) と (2)。どちらも `#[ignore]` 付き |
| 12 | 試験の宣言 | `render_draw_device_tests` を `awk` で切り出して `grep -c '^[[:space:]]*#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`。契約テストのファイルは同じ数え方 | `render_draw_device_tests` は `#[test]` が 12、`#[ignore` が 12。契約テストは `#[test]` が 5、`#[ignore` が 5 |
| 13 | device に触れない試験 | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_draw_tests` と `cargo test -p fandhe-silicon-contract --test backend_metal_no_recording --test backend_metal_unsafe_count` | 下の (3) |
| 14 | 型検査 | `cargo clippy -p fandhe-silicon-contract --all-targets --no-default-features --features backend-metal,graphics -- -D warnings`、同じコマンドに `--target aarch64-apple-darwin` を付けたもの | 2 組とも終了コード 0 |
| 15 | unsafe の差 | 各段の squash `<c>` で `git diff -U0 <c>^ <c> -- crates/contract/src/backend_metal.rs` の足した行・消した行から、コメント行を除いて `unsafe` の語を含む行を数える | 2/6 は足した行 3・消した行 0、`backend_metal_unsafe_count.rs` の `block` は 18 から 21。1/6・3/6・4/6・5/6 は足した行・消した行とも 0 |
| 16 | 依存の差 | 各段の squash で `git diff --stat <c>^ <c> -- Cargo.lock deps-approved.toml crates/core`、5/6 の `git diff -U0 5d60ed02^ 5d60ed02 -- crates/contract/Cargo.toml`、`make deps-check` | 5 段とも `--stat` は出力なし。5/6 の `Cargo.toml` の差は `[[test]]`・`name = "backend_metal_render_draw"`・`required-features` の 3 行と空行 1 行。`make deps-check` は終了コード 0 |
| 17 | main の push の CI | `gh run view 48200752239 --json conclusion,headSha,jobs`。`git merge-base --is-ancestor 5d60ed02 <headSha>` | run の conclusion `success`、headSha `63adc1154507eec8ecd45a5a666bdb4b0679d334`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`ci-complete` が `success`。`5d60ed02` は headSha の祖先（終了コード 0） |

(15)・(16) の `<c>^` は各段の 1 つ前のコミット。5 段は 1/6 が `2283e78f`（#21889）、2/6 が `e269c685`（#21890）、3/6 が `a31885d2`（#21904）、4/6 が `9ccc822c`（#21909）、5/6 が `5d60ed02`（#21913）。5/6 自身の push の run は cancelled で、祖先に持つ後の run の success を (17) に書いた。

(1) の出力（`git grep -n -E "fn (<名前>)\b" af40f0ab -- crates/contract/src/backend_metal.rs`。device に触れない 6 本と device の要る 12 本）。

```text
af40f0ab:crates/contract/src/backend_metal.rs:3937:    fn constants_accept_boundary_values() {
af40f0ab:crates/contract/src/backend_metal.rs:3945:    fn vertex_range_accepts_up_to_the_buffer_length_and_rejects_beyond() {
af40f0ab:crates/contract/src/backend_metal.rs:3953:    fn constants_reject_each_cause() {
af40f0ab:crates/contract/src/backend_metal.rs:3977:    fn constants_messages_start_with_the_operation_name() {
af40f0ab:crates/contract/src/backend_metal.rs:4003:    fn formats_reject_each_cause() {
af40f0ab:crates/contract/src/backend_metal.rs:4138:    fn request_checks_lost_before_rejected() {
af40f0ab:crates/contract/src/backend_metal.rs:23910:        fn draw_ex_records_one_triangle_draw_with_a_vertex_buffer_and_a_constant() {
af40f0ab:crates/contract/src/backend_metal.rs:23935:        fn draw_ex_with_depth_records_on_a_depth_recording() {
af40f0ab:crates/contract/src/backend_metal.rs:23960:        fn draw_records_with_no_constants() {
af40f0ab:crates/contract/src/backend_metal.rs:23978:        fn repeated_draws_are_recorded_in_order() {
af40f0ab:crates/contract/src/backend_metal.rs:24026:        fn constants_are_copied_at_the_call() {
af40f0ab:crates/contract/src/backend_metal.rs:24052:        fn draws_after_a_loss_return_device_lost() {
af40f0ab:crates/contract/src/backend_metal.rs:24082:        fn foreign_handles_are_rejected_with_device_mismatch() {
af40f0ab:crates/contract/src/backend_metal.rs:24113:        fn a_rejected_recording_returns_its_value() {
af40f0ab:crates/contract/src/backend_metal.rs:24137:        fn unknown_handles_are_rejected_with_the_operation_name_and_kind() {
af40f0ab:crates/contract/src/backend_metal.rs:24193:        fn invalid_constants_are_rejected() {
af40f0ab:crates/contract/src/backend_metal.rs:24235:        fn mismatched_formats_are_rejected() {
af40f0ab:crates/contract/src/backend_metal.rs:24269:        fn submit_render_still_returns_unsupported_after_draws() {
```

(2) の出力（契約テストのファイル `crates/contract/tests/backend_metal_render_draw.rs`）。

```text
af40f0ab:crates/contract/tests/backend_metal_render_draw.rs:145:fn draw_ex_and_draw_record_on_a_color_recording() {
af40f0ab:crates/contract/tests/backend_metal_render_draw.rs:170:fn draw_ex_records_on_a_depth_recording() {
af40f0ab:crates/contract/tests/backend_metal_render_draw.rs:187:fn rejected_inputs_leave_the_recording_usable() {
af40f0ab:crates/contract/tests/backend_metal_render_draw.rs:255:fn draw_ex_after_a_simulated_loss_is_device_lost() {
af40f0ab:crates/contract/tests/backend_metal_render_draw.rs:280:fn submit_render_returns_unsupported_after_draws() {
```

(3) の出力（`test result:` の行。`--ignored` は付けていない）。

```text
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 416 filtered out; finished in 0.00s
test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.21s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.12s
```

上の 3 行は、`render_draw_tests`、`backend_metal_no_recording`、`backend_metal_unsafe_count` の順。

## 描画の slots の照らしの部品（TASK-432 の 1/4）

`check_draw_layout(op, layout_slots, constant_slots)` は device にも Metal の API にも触れず、副作用が無い。

使う slot の列は、頂点バッファの slot（`DRAW_VERTEX_BUFFER_INDEX` の 0）の後に、渡した定数の slot を引数の順に並べたもの。次の順に当て、最初に当たった原因だけを `InvalidArgument` で返す。文は `{op}: ` で始まる。

| 順 | 原因 | 文 |
| -- | ---- | -- |
| 1 | 使う列に同じ番号が 2 回ある（2 回目に出た番号） | `{op}: duplicate slot in draw: {slot}` |
| 2 | 使う slot が `layout_slots` に無い（使う列の順で最初） | `{op}: slot {slot} is not in the binding layout` |
| 3 | `layout_slots` にあって使わない slot（`layout_slots` の順で最初） | `{op}: slot {slot} of the binding layout is not used by the draw` |

定数の slot の範囲・長さ・合計は `check_draw_constants` が照らし、この関数は見ない。

確かめ方（device は要らず、Linux でも流れる）。`record_draw` が `check_draw_constants` の直後に呼ぶ（次の節）。

```text
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_draw_tests
```

| 試験 | 内容 |
| ---- | ---- |
| `layout_accepts_matching_slots` | 一致する 3 通りが通る |
| `layout_rejects_a_used_slot_missing_from_the_layout` | 配置に無い slot と、使う列の順の最初 |
| `layout_rejects_a_missing_vertex_buffer_slot` | 配置に slot 0 が無い |
| `layout_rejects_a_layout_slot_the_draw_does_not_use` | 使わない slot と、`slots` の順の最初 |
| `layout_rejects_a_duplicate_used_slot` | 定数どうし、頂点 slot と定数 0 の重複 |
| `layout_reports_the_first_cause` | 複数に当たるとき上の順の最初の原因 |
| `layout_messages_start_with_the_operation_name` | `draw`・`draw_ex` で文が `{op}: ` で始まる |

## 描画の記録への slots の照らしの接続（TASK-432 の 2/4）

`MetalDevice::record_draw` は、描画のパイプラインの表の項目から作成時の `BindingLayout` の `slots` を複製し（錠は値を取り出す間だけ）、値の検査の中で `check_draw_constants` の直後・`check_draw_vertex_range` の前に `check_draw_layout(op, slots, 渡した定数の slot の列)` を呼ぶ。拒否のときは encoder に何も設定せず、記録先の表・記録・数は変わらない。`RenderPipelineEntry` の `layout` を製品のコードが読む。

device の要る試験と契約テストは、呼び出しに合う `slots` のパイプラインで呼ぶ。定数を渡さない `draw`・`draw_ex(.., &[])` は `slots: [0]`（頂点関数 `bare_vertex`、slot 0 の列だけを読む）、定数 slot 1 を渡す `draw_ex` は `slots: [0, 1]`。試験の名前は変えていない。`mismatched_formats_are_rejected` は拒否の文に `format` を含むことを照らし、原因が形式の食い違いであることを見分ける。

確かめ方（`--ignored` は付けない）:

```text
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_draw_tests
cargo test -p fandhe-silicon-contract --test backend_metal_no_recording --test backend_metal_unsafe_count
make darwin-clippy
```

## slots の照らしの device の要る試験（TASK-432 の 3/4）

`render_draw_device_tests` に 4 本、契約テストに 2 本を足した。どれも `#[ignore]` 付きで、macOS では ignored になる。拒否の試験は、拒否の後に件数が増えないことと、同じ記録先へ正しい引数で続けて記録できることも照らす（契約テストは公開の口に件数が無いので、続く呼び出しが `Ok(())` であることだけを照らす）。

| 試験 | 入力と断言 |
| ---- | ---------- |
| `draw_ex_rejects_a_constant_slot_missing_from_the_layout` | `slots: [0]` に定数 slot 1。文に `slot 1 is not in the binding layout` |
| `draw_rejects_a_layout_slot_the_draw_does_not_use` | `slots: [0, 1]` に `draw`・`draw_ex(.., &[])`。文に `slot 1 of the binding layout is not used by the draw` |
| `draw_rejects_a_layout_without_the_vertex_buffer_slot` | `slots: [1]`。文に `slot 0 is not in the binding layout` |
| `draw_ex_accepts_a_constant_total_of_exactly_the_limit_and_rejects_one_more` | `slots: [0, 1, 2]`。定数の合計 4096 バイトは記録され、4097 バイトは `constants total` の文で拒まれる |
| `draw_rejects_slots_that_do_not_match_the_layout`（契約テスト） | 上の 3 つの拒否を公開の口から呼ぶ（`slots: [1]` の頂点バッファ slot の欠落を含む） |
| `draw_ex_accepts_a_constant_total_of_exactly_the_limit_and_rejects_one_more`（契約テスト） | 合計の境を公開の口から呼ぶ |

確かめ方（device は要らない。`--ignored` は付けない）:

```text
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_draw_tests
cargo test -p fandhe-silicon-contract --test backend_metal_no_recording --test backend_metal_unsafe_count
make darwin-clippy
```

## 完了の条件の確かめ（slots の照らし）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-432。ポインタのみ）。

時点のコミット: `09645894`。

device の要る試験は `#[ignore]` 付きの名前と入力で引き、`--ignored` は付けていない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 使う slot が `slots` に無い | device に触れない `layout_rejects_a_used_slot_missing_from_the_layout`。`#[ignore]` 付き `draw_ex_rejects_a_constant_slot_missing_from_the_layout`（`slots: [0]` に定数 slot 1）。契約テスト `draw_rejects_slots_that_do_not_match_the_layout` | 名前は (1) と (2) の `git grep` で引く。後ろの 2 本は `#[ignore]` 付き |
| 2 | `slots` にあって使わない slot | device に触れない `layout_rejects_a_layout_slot_the_draw_does_not_use`。`#[ignore]` 付き `draw_rejects_a_layout_slot_the_draw_does_not_use`（`slots: [0, 1]` に `draw` と `draw_ex(.., &[])`）。契約テストは (1) と同じ | 名前は (1) と (2)。後ろの 2 本は `#[ignore]` 付き |
| 3 | 頂点バッファの slot 0 が無い | device に触れない `layout_rejects_a_missing_vertex_buffer_slot`。`#[ignore]` 付き `draw_rejects_a_layout_without_the_vertex_buffer_slot`（`slots: [1]`）。契約テストは (1) と同じ | 名前は (1) と (2)。後ろの 2 本は `#[ignore]` 付き |
| 4 | 使う列の重複 | device に触れない `layout_rejects_a_duplicate_used_slot`（定数どうしの重複と、頂点 slot と定数 slot 0 の重複）。`#[ignore]` 付きの試験は無い | 名前は (1)。device に触れない |
| 5 | 複数に当たるときの順 | device に触れない `layout_reports_the_first_cause`。`#[ignore]` 付きの試験は無い | 名前は (1)。device に触れない |
| 6 | 一致する組と文の始まり | device に触れない `layout_accepts_matching_slots`（`[0]`・`[0, 1]` と定数 slot 1・`[0, 1, 5]` と定数 slot 5 と 1）と `layout_messages_start_with_the_operation_name`（`draw`・`draw_ex` で文が操作の名前で始まる） | 名前は (1)。どちらも device に触れない |
| 7 | 記録への接続 | `record_draw` の値の検査の中で `check_draw_constants` の直後・`check_draw_vertex_range` の前に `check_draw_layout` を呼ぶ | (3) の `git grep` の最後の 1 行（呼び出しは 1 か所） |
| 8 | 定数の合計の境 | `#[ignore]` 付き `draw_ex_accepts_a_constant_total_of_exactly_the_limit_and_rejects_one_more`（`slots: [0, 1, 2]`。2048 バイト 2 件の合計 4096 は記録され、2048 バイトと 2049 バイトの合計 4097 は `constants total` の文で拒まれる）と、同名の契約テスト | 名前は (1) と (2)。どちらも `#[ignore]` 付き |
| 9 | 試験の宣言 | `render_draw_device_tests` を行の範囲で切り出して `grep -c '^[[:space:]]*#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`。契約テストのファイルは同じ数え方 | `render_draw_device_tests` は `#[test]` が 16、`#[ignore` が 16。契約テストは `#[test]` が 7、`#[ignore` が 7 |
| 10 | device に触れない試験 | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_draw_tests` と `cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --test backend_metal_no_recording --test backend_metal_unsafe_count` | 下の (4) |
| 11 | 型検査 | `cargo clippy -p fandhe-silicon-contract --all-targets --no-default-features --features backend-metal,graphics -- -D warnings`、同じコマンドに `--target aarch64-apple-darwin` を付けたもの | 2 組とも終了コード 0 |
| 12 | unsafe の差 | 各段の squash `<c>` で `git diff -U0 <c>^ <c> -- crates/contract/src/backend_metal.rs` の足した行・消した行から、コメント行を除いて `unsafe` の語を含む行を数える。`backend_metal_unsafe_count.rs`・`common_unsafe_count_samples.rs`・`backend_metal_no_recording.rs` は `b947d847^` から `3ce44dc6` までの差を `--stat` で見る | 3 段とも 0 行。3 つの試験ファイルの差は出力なし |
| 13 | 依存の差 | 各段の squash で `git diff --stat <c>^ <c> -- Cargo.lock deps-approved.toml crates/contract/Cargo.toml crates/core`、`make deps-check` | 3 段とも `--stat` は出力なし。`make deps-check` は終了コード 0 |
| 14 | main の push の CI | `gh run view 48235528535 --json conclusion,headSha,jobs`。`git merge-base --is-ancestor 3ce44dc6 <headSha>` | run の conclusion `success`、headSha `3ce44dc64ed85ee8222b44cc335a1e3d51fedc0b`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`make check (editorconfig-checker + shellcheck)`・`ci-complete` が `success`。`3ce44dc6` は headSha と同じコミットで、祖先の確かめは終了コード 0 |

(12)・(13) の `<c>^` は各段の 1 つ前のコミット。3 段は 1/4 が `b947d847`（#21928）、2/4 が `3c9cd0fc`（#21934）、3/4 が `3ce44dc6`（#21936）。

(1) の出力（`git grep -n -E "fn (<名前>)\b" 09645894 -- crates/contract/src/backend_metal.rs`。device に触れない 7 本と `#[ignore]` 付き 4 本）。

```text
09645894:crates/contract/src/backend_metal.rs:3975:    fn layout_accepts_matching_slots() {
09645894:crates/contract/src/backend_metal.rs:3982:    fn layout_rejects_a_used_slot_missing_from_the_layout() {
09645894:crates/contract/src/backend_metal.rs:3990:    fn layout_rejects_a_missing_vertex_buffer_slot() {
09645894:crates/contract/src/backend_metal.rs:3996:    fn layout_rejects_a_layout_slot_the_draw_does_not_use() {
09645894:crates/contract/src/backend_metal.rs:4010:    fn layout_rejects_a_duplicate_used_slot() {
09645894:crates/contract/src/backend_metal.rs:4018:    fn layout_reports_the_first_cause() {
09645894:crates/contract/src/backend_metal.rs:4027:    fn layout_messages_start_with_the_operation_name() {
09645894:crates/contract/src/backend_metal.rs:25125:        fn draw_ex_rejects_a_constant_slot_missing_from_the_layout() {
09645894:crates/contract/src/backend_metal.rs:25149:        fn draw_rejects_a_layout_slot_the_draw_does_not_use() {
09645894:crates/contract/src/backend_metal.rs:25187:        fn draw_rejects_a_layout_without_the_vertex_buffer_slot() {
09645894:crates/contract/src/backend_metal.rs:25214:        fn draw_ex_accepts_a_constant_total_of_exactly_the_limit_and_rejects_one_more() {
```

(2) の出力（契約テストのファイル `crates/contract/tests/backend_metal_render_draw.rs`）。

```text
09645894:crates/contract/tests/backend_metal_render_draw.rs:342:fn draw_rejects_slots_that_do_not_match_the_layout() {
09645894:crates/contract/tests/backend_metal_render_draw.rs:401:fn draw_ex_accepts_a_constant_total_of_exactly_the_limit_and_rejects_one_more() {
```

(3) の出力（`git grep -n 'check_draw_layout(' 09645894 -- crates/contract/src/backend_metal.rs` の関数の定義の行と、製品のコードの呼び出しの行。残りは `render_draw_tests` の中の呼び出し）。

```text
09645894:crates/contract/src/backend_metal.rs:3461:fn check_draw_layout(
09645894:crates/contract/src/backend_metal.rs:17971:                    super::check_draw_layout(op, &found.layout_slots, &constant_slots)?;
```

(4) の出力（`test result:` の行。`--ignored` は付けていない）。

```text
test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 423 filtered out; finished in 0.00s
test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.22s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
```

上の 3 行は、`render_draw_tests`、`backend_metal_no_recording`、`backend_metal_unsafe_count` の順。
