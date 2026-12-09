# 描画先の大きさの上限超過を拒む検査と試験の対応（TASK-1247）の所在と本リポの現状

`create_offscreen_target`・`create_offscreen_target_with_depth` が、幅・高さの 0 と `limits().max_texture_size` の超過に `InvalidArgument` を返す検査と、Metal・Vulkan でそれを確かめる既存の試験の対応を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1247。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 共通の部品 | `crates/core/src/graphics/target_check.rs` の `validate_offscreen_target_size`。幅・高さの 0 と上限の超過は `InvalidArgument`、上限ちょうどは通す（[offscreen-target-check](offscreen-target-check.md)） | `git grep -n 'fn validate_offscreen_target_size' -- crates/core/src` |
| Metal | `crates/contract/src/backend_metal.rs` の `offscreen_target_plan`・`offscreen_pair_plan` が `validate_offscreen_target_size` を呼ぶ。2 つの口は `self.limits.max_texture_size` を渡す。照らす順は `offscreen_target_request`（[metal-offscreen-checks](metal-offscreen-checks.md)） | `git grep -n 'validate_offscreen_target_size\|fn offscreen_target_request' -- crates/contract/src/backend_metal.rs` |
| Vulkan | `crates/contract/src/backend_vulkan/graphics.rs` の `plan_targets` が `validate_offscreen_target_size(width, height, max_texture_size)` を呼ぶ。`check_target_limits` が形式ごとの `maxExtent` と framebuffer の上限を照らす。照らす順は `check_target_request`（[vulkan-offscreen-checks](vulkan-offscreen-checks.md)） | `git grep -n 'validate_offscreen_target_size\|fn check_target_limits\|fn check_target_request' -- crates/contract/src/backend_vulkan/graphics.rs` |

## 検査の順と比べる値

Metal の順は `offscreen_target_request` に従う。ロストの照らし、完了の通知の駆動と世代の取得、もう 1 度のロストの照らし、入力の計画（大きさ、バイト数、形式の写しの順）、Metal の作成。0 と上限の超過は、Metal を呼ぶ前に `InvalidArgument` を返す。
比べる値は `MetalDeviceProvider` の `request` が `LimitsTable` の `max_texture_size` に入れる定数 `MAX_TEXTURE_SIZE`（16384）で、device が持つ。

Vulkan の順は `check_target_request` に従う。ロストの照らし、`plan_targets`（0・`max_texture_size` の超過・バイト数のあふれは `InvalidArgument`、写せない形式は `Unsupported`）、版の照らし、下位の呼び出しの有無、作る image の全部についての形式と用途の問合せと `check_target_limits`、作成。
`plan_targets` が比べる値は `limits().max_texture_size` で、`limits_table` が物理 device の `maxImageDimension2D` から組み立てる。`check_target_limits` は形式の `maxExtent` と framebuffer の上限（`maxFramebufferWidth`・`maxFramebufferHeight`）の小さい方と比べ、超えれば `InvalidArgument`、image は作らない。

`max_texture_size` の超過は、Vulkan でも下位の API を呼ぶ前に拒む。形式ごとの上限と framebuffer の上限による拒否は形式の問合せ（下位の呼び出し）の後になる。このため、上限ちょうどの大きさは `validate_offscreen_target_size` を通っても、Vulkan では `check_target_limits` で `InvalidArgument` になりうる。上限ちょうどの試験はこの結果も受ける。通った後の作成が成功するか `AllocationFailed` になるかは、下の各試験の欄のとおり。

上限の値そのものの照合は、能力の問合せと device の取得の頁・試験が持つ（[capability-query-list](capability-query-list.md)・[vulkan-device-request](vulkan-device-request.md)）。

## 試験の対応

### device に触らない試験

| 試験の名前 | 所在 | 呼ぶ口 | 入力 | 照らす値 |
| ---------- | ---- | ------ | ---- | -------- |
| `offscreen_request_tests::rejected_sizes_are_invalid_argument_for_every_format` | `backend_metal.rs` | `CheckedTarget::color`・`color_and_depth` と `offscreen_target_request` | 6 つの大きさ（0 と上限+1 を含む。上限は 16384）× 3 形式、色だけの口と深度との組の口 | `InvalidArgument`。同じ引数なら同じ値で、形式の写しは呼ばない |
| `offscreen_request_tests::a_lost_device_wins_over_rejected_sizes_without_driving` | `backend_metal.rs` | `offscreen_target_request` | ロスト済みで、0 と上限超過の大きさ | `DeviceLost`。呼ぶのは照らしだけで、駆動も計画も呼ばない |
| `offscreen_target_tests::plan_rejects_zero_and_over_limit_sizes` | `backend_metal.rs` | `offscreen_target_plan` | 4 つの大きさ（0×720・1280×0・上限+1×1・1×上限+1）× 深度あり・なし | `InvalidArgument` |
| `tests::plan_rejects_zero_and_over_limit_sizes` | `backend_vulkan/graphics.rs` | `plan_targets` | Metal と同じ 4 つの大きさ × 深度あり・なし。上限×上限も | 4 つは `InvalidArgument`、上限×上限は通る |
| `tests::plan_rejects_a_byte_count_overflow` | `backend_vulkan/graphics.rs` | `plan_targets` | `u32::MAX`×`u32::MAX` の `Rgba32Float`、上限は `u32::MAX` | `InvalidArgument` |
| `zero_width_or_height_is_rejected`・`limit_exact_is_accepted`・`limit_plus_one_is_rejected`・`limit_from_limits_table` ほか | `crates/core/tests/graphics_target_check.rs` | `validate_offscreen_target_size` | 0・上限ちょうど・上限+1・`LimitsTable` の値 | 0 と上限+1 は `InvalidArgument`、上限ちょうどは通る |
| `target_check_size_*`（5 本） | `crates/core/src/graphics/target_check.rs`（単体試験） | `validate_offscreen_target_size` | 0・上限超過・上限ちょうど・`u32::MAX` の上限・上限 0 | 拒否と通過 |

### device の要る試験（公開の口から 0 と上限超過）

| 試験の名前 | 所在 | 呼ぶ口 | 入力 | 照らす値 |
| ---------- | ---- | ------ | ---- | -------- |
| `zero_and_over_limit_sizes_are_invalid_argument_through_the_public_device` | `crates/contract/tests/backend_metal_offscreen_checks.rs` | device の `graphics()` の `create_offscreen_target`・`create_offscreen_target_with_depth` | 5 つの大きさ（0×720・1280×0・0×0・上限+1×1・1×上限+1）× 3 形式。上限は `limits().max_texture_size` | どの呼び出しも `InvalidArgument`。拒否の前後に作って破棄した 1×1 の描画先の識別子が 1 つだけ進む |
| 同名 | `crates/contract/tests/backend_vulkan_offscreen_checks.rs` | 同上 | 上の 5 つに `u32::MAX`×`u32::MAX` を足した 6 つ × 3 形式 | 同上 |

### device の要る試験（上限ちょうど）

| 試験の名前 | 所在 | 呼ぶ口 | 入力 | 照らす値 |
| ---------- | ---- | ------ | ---- | -------- |
| `one_target_of_one_gib_is_created_or_reports_its_exact_bytes` | `crates/contract/tests/backend_metal_offscreen_size.rs` | `create_offscreen_target` | 16384×16384 の `Rgba8Unorm` | `max_texture_size == 16384`。結果は作れた（すぐ破棄）か、1 GiB ちょうどの `AllocationFailed`。ほかはパニック。`offscreen_size: ...` の 1 行を出す |
| `one_target_of_four_gib_is_created_or_reports_its_exact_bytes` | `crates/contract/tests/backend_metal_offscreen_large.rs` | `create_offscreen_target` | 16384×16384 の `Rgba32Float` | 作れたか、4 GiB ちょうどの `AllocationFailed` |
| `a_target_at_the_size_limit_is_created_or_reports_its_exact_cause` | `crates/contract/tests/backend_vulkan_offscreen_checks.rs` | 2 つの口（深度は `Depth32Float`） | `limits().max_texture_size` 四方の `Rgba8Unorm` | 作れた・`InvalidArgument`・上限×上限×4 の `AllocationFailed` のどれか。`offscreen_limit: ...` の行を 1 つの口ごとに出す |
| `device_tests::a_target_at_the_size_limit_is_created_or_reports_its_exact_cause` | `crates/contract/src/backend_vulkan/graphics.rs` | `create_offscreen_target` | 同上（呼び出しを記録する下位の層を挟む） | `InvalidArgument` のときは `image` の呼び出しが 0 回。どの結果でも表に何も残らない |

これらはどれも `#[ignore]` 付きで、1 GiB・4 GiB と Vulkan の上限ちょうどの試験は上限の大きさを確保するので単独で流す。

## 確かめ方

device に触らない試験は次のコマンドで流れる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --lib offscreen_request_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --lib offscreen_target_tests::plan_rejects_zero_and_over_limit_sizes
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::graphics::tests::plan_rejects
cargo test -p fandhe-silicon-core --features graphics --test graphics_target_check
cargo test -p fandhe-silicon-core --features graphics --lib target_check_size
```

結果は順に `9 passed`・`1 passed`・`2 passed`・`9 passed`・`5 passed`（いずれも `0 failed`）。
device の要る試験は `--ignored` を付けない限り流れない。

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1247。ポインタのみ）。

時点のコミット: `5b4554e5`（1/2 の squash、#21984）。`docs/spec` の gitlink は `c4ee3ed8`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `git grep -n 'fn <名前>(' 5b4554e5 -- <パス>`。各関数の直前の `//` と `#[` の行が続く範囲で `#[test]`・`#[ignore` の行を `awk` で数える | 下の表。device に触らない試験は `#[test]` が 1、`#[ignore` が 0。device の要る 7 本は `#[test]` が 1、`#[ignore` が 1 |
| 2 | コメントの行だけの差 | `git diff -U0 5b4554e5^ 5b4554e5 -- crates` の足した行・消した行を取り、`//` で始まらない行を数える | 足した行 4、消した行 3、`//` で始まらない行は 0。触ったファイルは `crates/contract/tests/` の 3 つ（`git diff --stat`） |
| 3 | device に触らない試験 | 「確かめ方」の 5 つのコマンドを作業木の HEAD で流した（時点のコミットとは別）。`--ignored` は付けていない | 5 つとも終了コード 0。`test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 635 filtered out`・`1 passed; … 643 filtered out`・`2 passed; … 238 filtered out`・`9 passed; … 0 filtered out`・`5 passed; … 246 filtered out` |
| 4 | 依存 0・unsafe 0 | `git diff --stat 5b4554e5^ 5b4554e5 -- Cargo.lock deps-approved.toml`、`git diff -U0 5b4554e5^ 5b4554e5 -- crates` の足した行・消した行のうち `unsafe` を含む行の数、`make deps-check` | 1 つ目は出力なし、2 つ目は 0、`make deps-check` は終了コード 0 |
| 5 | main の push の CI | `gh run view 48399238299 --json conclusion,headSha,jobs`（run の番号 4523）。`git merge-base --is-ancestor 5b4554e5 <headSha>` | event `push`・branch `main`・conclusion `success`、headSha `5b4554e59e7acc87d061e5bc441ea5ec60ce0fda`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `success`。`5b4554e5` は headSha の祖先（終了コード 0） |

(1) の表。所在は `5b4554e5` の時点の行。

| 試験の名前 | 所在 | 行 | `#[test]` | `#[ignore` | `#[ignore]` の文言 |
| ---------- | ---- | -- | --------- | ---------- | ------------------ |
| `offscreen_request_tests::rejected_sizes_are_invalid_argument_for_every_format` | `crates/contract/src/backend_metal.rs` | 4610 | 1 | 0 | なし |
| `offscreen_request_tests::a_lost_device_wins_over_rejected_sizes_without_driving` | 同上 | 4588 | 1 | 0 | なし |
| `offscreen_target_tests::plan_rejects_zero_and_over_limit_sizes` | 同上 | 4275 | 1 | 0 | なし |
| `tests::plan_rejects_zero_and_over_limit_sizes` | `crates/contract/src/backend_vulkan/graphics.rs` | 1361 | 1 | 0 | なし |
| `tests::plan_rejects_a_byte_count_overflow` | 同上 | 1374 | 1 | 0 | なし |
| `zero_and_over_limit_sizes_are_invalid_argument_through_the_public_device` | `crates/contract/tests/backend_metal_offscreen_checks.rs` | 64 | 1 | 1 | `touches the Metal device; run only in a dedicated device session` |
| 同名 | `crates/contract/tests/backend_vulkan_offscreen_checks.rs` | 60 | 1 | 1 | `requires a Vulkan device` |
| `one_target_of_one_gib_is_created_or_reports_its_exact_bytes` | `crates/contract/tests/backend_metal_offscreen_size.rs` | 22 | 1 | 1 | `touches the Metal device and allocates 1 GiB; run alone in a dedicated device session` |
| `one_target_of_four_gib_is_created_or_reports_its_exact_bytes` | `crates/contract/tests/backend_metal_offscreen_large.rs` | 21 | 1 | 1 | `touches the Metal device and allocates 4 GiB; run alone in a dedicated device session` |
| `a_target_at_the_size_limit_is_created_or_reports_its_exact_cause` | `crates/contract/tests/backend_vulkan_offscreen_checks.rs` | 172 | 1 | 1 | `requires a Vulkan device` |
| `device_tests::a_target_at_the_size_limit_is_created_or_reports_its_exact_cause` | `crates/contract/src/backend_vulkan/graphics.rs` | 2407 | 1 | 1 | `requires a Vulkan device` |
| `zero_width_or_height_is_rejected`・`limit_exact_is_accepted`・`limit_plus_one_is_rejected`・`limit_from_limits_table` | `crates/core/tests/graphics_target_check.rs` | 19・26・33・40 | 各 1 | 各 0 | なし。ファイル全体の `#[test]` は 9 |
| `target_check_size_*` | `crates/core/src/graphics/target_check.rs` | 213〜240 | 各 1 | 各 0 | なし。本数は 5 |

(4) の `5b4554e5^` は、1/2 の 1 つ前のコミット。
