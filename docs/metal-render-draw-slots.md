# Metal の背後実装の描画の slots の照らし（TASK-432）

描画の slots の照らしの部品・描画の記録への接続・device の要る試験・完了の条件の確かめを置く。
描画の記録の所在と照らす順は [metal-render-draw](./metal-render-draw.md) にある。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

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
