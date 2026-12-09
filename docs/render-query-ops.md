# 描画パスの問合せの組の種類と添字の照らしと記録先の数え（TASK-840）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-840。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| 問合せの組の種類と添字の照らし `check_query_use` | `crates/core/src/graphics/render_query.rs`（`graphics` モジュールから公開） |
| 使った問合せの数え | `crates/core/src/graphics.rs` の `RenderEncoder`（非公開の欄 `used_queries` と `__backend_use_query`・`__backend_used_query_set_ids`） |

## 種類と添字の照らし

`check_query_use(query_set, expected, index)` は、組の種類が `expected` と違うとき `InvalidArgument` で拒む。種類が合うときは `check_query_index` に組の個数と添字を渡した結果をそのまま返す。種類の照らしが先で、添字が範囲外でも種類が違えば種類の食い違いで拒む。device・状態には触れない。

## 記録先の数え

- `RenderEncoder` は使った（組の識別子, 添字）の対を非公開の欄で持つ。作った時点は空で、`__backend_new_rejected` で作った記録先も空から始まる。
- `__backend_use_query` は対を登録する。同じ対が既にあるときは `InvalidArgument` で拒み、数えは変わらない。同じ組の別の添字、別の組の同じ添字は別の対。
- `__backend_used_query_set_ids` は使った組の識別子を、重ならない形の昇順で返す。
- 数えは記録先ごとで、ある記録先の登録はほかの記録先に影響しない。

## 試験

`crates/core/src/graphics/render_query.rs` の `mod tests` が、種類の違い・添字の境界・2 回目の拒否と数えの不変・記録先ごとの独立・識別子の一覧を確かめる。`check_query_use` の rustdoc に通る例が 1 本ある。

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --features graphics --lib graphics::render_query
cargo test -p fandhe-silicon-core --features graphics --doc graphics
make doctest-error-code-check
```

## タイムスタンプの書き込みとパイプライン統計の開始の操作（6/8）

### 所在

| 内容 | 場所 |
| ---- | ---- |
| 必須の 2 操作 `write_timestamp`・`begin_pipeline_statistics_query`（既定の本体は無い） | `crates/core/src/graphics.rs` の `GraphicsOps` |
| 試験用の device の返し・`submit_render` の組の生存の照らし | `crates/core/src/stub_device.rs` の `StubGraphics` |
| Metal・Vulkan の返し | `crates/contract/src/backend_metal.rs`・`crates/contract/src/backend_vulkan/graphics.rs` |

2 操作とも `(&self, &mut RenderEncoder, &QuerySetHandle, u32) -> Result<(), ContractError>`。`QuerySetOps::write_timestamp`（`CommandEncoder` を受ける別の trait の操作）とは別で、互いに数えない。

### 試験用の device

- 問合せの組の表は device の `query_sets()` と描画の口で共有する。`StubGraphics::new` だけで作ったときは自分の空の表を持つ。
- `write_timestamp` は、記録先（拒否の値・別の device・破棄した描画先）、組（別の device は `DeviceMismatch`、世代・表・種類・個数の違いは `InvalidArgument`）、`check_query_use`（種類は `Timestamp`）、同じ（組, 添字）の 2 回目の順に照らし、通れば何も記録せず `Ok(())` を返す。拒んだ呼び出しは数えを変えない。
- `begin_pipeline_statistics_query` は記録先を照らした後、組と添字を見ずに `Unsupported` を返す。
- `submit_render` は、既存の照らしの後に、記録先が使った組が表に無ければ印を払い出さず `InvalidArgument` を返す。表の錠は印の払い出しの後まで持つ。

### Metal・Vulkan

2 操作とも引数を照らさず `Unsupported { op: <操作名>, .. }` を返す。

### 試験

`crates/core/src/stub_device.rs` の `mod tests` が上の照らしの順・数え・拒否で印が進まないことを確かめる。`crates/core/tests/graphics_ops_doctest_shape.rs` が必須の操作の数（28）と `compile_fail,E0046` の例の数（17）を確かめ、`GraphicsOps` の rustdoc に 2 操作それぞれを欠く例がある。

```bash
cargo test -p fandhe-silicon-core --features test-support,graphics --lib stub_device
cargo test -p fandhe-silicon-core --features graphics --test graphics_ops_doctest_shape --test graphics_types
cargo test -p fandhe-silicon-core --features graphics --doc graphics
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan -- -D warnings
make darwin-clippy
```

## 外の crate からの試験（7/8）

公開のパスだけを使う統合テスト 2 本で、2 操作と `check_query_use` の型と返しを外から固定する。

| ファイル | feature | 確かめること |
| -------- | ------- | ------------ |
| `crates/core/tests/graphics_query_ops_types.rs` | `graphics` | 2 操作と `check_query_use` の引数と戻りの型、種類違い・添字の境界の入力 |
| `crates/core/tests/graphics_query_ops_stub.rs` | `test-support`・`graphics` | 書き込みの受理と 2 回目の拒否、別の device の記録先と組の拒否、破棄した組・描画先の拒否、統計の開始の `Unsupported`、破棄した組を使った記録の投入の拒否 |

```bash
cargo test -p fandhe-silicon-core --features graphics --test graphics_query_ops_types
cargo test -p fandhe-silicon-core --features test-support,graphics --test graphics_query_ops_stub
```

## 完了の条件の確かめ（8/8）

`3ce44dc64ed85ee8222b44cc335a1e3d51fedc0b` の時点で本リポで観測できた事実だけを記録する（ポインタ: `docs/spec/05-tasks.md` の TASK-840）。GPU なしの Linux で実行した。段ごとの squash の commit は 5/8 が `8491eab7`、6/8 が `386cfe43`、7/8 が `cddb39a5`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | `check_query_use` の種類と添字の照らし | `cargo test -p fandhe-silicon-core --features graphics --lib graphics::render_query`、`cargo test -p fandhe-silicon-core --features graphics --test graphics_query_ops_types` | `query_use_type_mismatch_is_rejected`・`query_use_index_boundaries` を含む 6 passed。外の crate の `query_use_fn_signature_has_listed_type`・`check_query_use_boundary_inputs` を含む 3 passed |
| (2) | 記録先の数え（2 回目の拒否・数えの不変・記録先ごとの独立） | 同上、`cargo test -p fandhe-silicon-core --features test-support,graphics --test graphics_query_ops_stub` | `encoder_counts_used_queries`・`encoder_counts_are_independent` が ok。`write_timestamp_accepts_once_per_index`・`query_counts_are_independent_per_encoder` を含む 8 passed |
| (3) | `GraphicsOps` の 2 操作の署名と既定の本体が無いこと | `cargo test -p fandhe-silicon-core --features graphics --test graphics_query_ops_types`、`cargo test -p fandhe-silicon-core --features graphics --test graphics_ops_doctest_shape --test graphics_types`、`cargo test -p fandhe-silicon-core --features graphics --doc graphics`、`grep -n 'compile_fail,E0046' crates/core/src/graphics.rs`、`make doctest-error-code-check` | `query_op_signatures_have_listed_types` が ok。`each_e0046_example_lacks_exactly_one_operation` が ok で、必須の操作は 28、局所の実装を持つ `compile_fail,E0046` の例は 17 本（`grep` も 17 行）。本節の 6/8 の記述（28・17）と合う。`graphics_types` は 7 passed。doctest は 31 passed の実行が 2 つ。`make doctest-error-code-check` は終了コード 0 |
| (4) | 試験用の device の `write_timestamp` の照らしの順と `begin_pipeline_statistics_query` | `cargo test -p fandhe-silicon-core --features test-support,graphics --lib stub_device`、同 `--test graphics_query_ops_stub` | `--lib stub_device` は 63 passed で、`write_timestamp_counts_each_set_and_index_once`・`write_timestamp_rejects_bad_sets`・`query_ops_check_the_encoder_first`・`begin_pipeline_statistics_query_is_unsupported`・`device_shares_query_set_table_with_graphics` が ok。外の crate の `write_timestamp_rejects_foreign_and_destroyed_sets`・`query_ops_reject_other_device_encoder`・`query_ops_reject_destroyed_target_encoder`・`stub_device_does_not_create_non_timestamp_sets`・`begin_pipeline_statistics_query_is_unsupported` が ok |
| (5) | `submit_render` が破棄した組を拒み、印が進まないこと | 同上 | `submit_render_checks_used_sets_are_alive`・`rejected_submit_does_not_issue_a_token`・`write_timestamp_does_not_consume_encoder_and_submit_checks_sets` が ok |
| (6) | Metal・Vulkan の 2 操作の所在 | `grep -n 'fn write_timestamp\|fn begin_pipeline_statistics_query' crates/contract/src/backend_metal.rs crates/contract/src/backend_vulkan/graphics.rs`、`cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan -- -D warnings` | Vulkan は `graphics.rs` の 942・951 行目、Metal は `backend_metal.rs` の 19014・19023 行目（18503 行目の `write_timestamp` は別の trait の操作）。clippy は終了コード 0 |
| (7) | 段ごとの依存・manifest・unsafe の差 | `git diff --name-only <squash>^..<squash> -- Cargo.lock deps-approved.toml scripts .github docs/spec 'crates/*/Cargo.toml'`、`git diff -U0 <squash>^..<squash>` の足した行の `unsafe` の数、`git diff --stat 386cfe43^..386cfe43 -- crates/contract`、`grep -n forbid crates/core/src/lib.rs` | `8491eab7`・`386cfe43` は 0 件。`cddb39a5` は `crates/core/Cargo.toml` の 1 件で、差は `[[test]]` 2 節（`graphics_query_ops_types` が `required-features = ["graphics"]`、`graphics_query_ops_stub` が `required-features = ["test-support", "graphics"]`。+8 行）だけ。足した行の `unsafe` は 3 つとも 0 行。`386cfe43` の `crates/contract` の差は `backend_metal.rs` の +18 と `backend_vulkan/graphics.rs` の +18 だけ。`lib.rs:46` に `#![forbid(unsafe_code)]` |
| (8) | main の push の CI | `gh run view 48232467852 --json status,conclusion,headSha,event,headBranch` | run 48232467852（`CI`、event `push`、branch `main`）が `completed` / `success`。`headSha` は `cddb39a5eb25ded4883f12e14cf7e3f54f49a2e0` で、7/8 のマージの commit そのもの |

品質ゲートの終了コード: `make check`・`make verify`・`make deny`・`make build-profiles`・`make doctest-error-code-check` はいずれも 0。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-840）。

### 確かめ方（8/8）

```sh
cargo test -p fandhe-silicon-core --features graphics --lib graphics::render_query
cargo test -p fandhe-silicon-core --features test-support,graphics --lib stub_device
cargo test -p fandhe-silicon-core --features graphics --test graphics_ops_doctest_shape --test graphics_types
cargo test -p fandhe-silicon-core --features graphics --test graphics_query_ops_types
cargo test -p fandhe-silicon-core --features test-support,graphics --test graphics_query_ops_stub
cargo test -p fandhe-silicon-core --features graphics --doc graphics
grep -n 'compile_fail,E0046' crates/core/src/graphics.rs
make doctest-error-code-check
grep -n 'fn write_timestamp\|fn begin_pipeline_statistics_query' crates/core/src/graphics.rs crates/core/src/stub_device.rs crates/contract/src/backend_metal.rs crates/contract/src/backend_vulkan/graphics.rs
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan -- -D warnings
git diff --name-only 8491eab7^..8491eab7 -- Cargo.lock deps-approved.toml scripts .github docs/spec 'crates/*/Cargo.toml'
git diff --name-only 386cfe43^..386cfe43 -- Cargo.lock deps-approved.toml scripts .github docs/spec 'crates/*/Cargo.toml'
git diff --name-only cddb39a5^..cddb39a5 -- Cargo.lock deps-approved.toml scripts .github docs/spec 'crates/*/Cargo.toml'
git diff cddb39a5^..cddb39a5 -- crates/core/Cargo.toml
git diff --stat 386cfe43^..386cfe43 -- crates/contract
grep -n forbid crates/core/src/lib.rs
gh run view 48232467852 --json status,conclusion,headSha,event,headBranch
```
