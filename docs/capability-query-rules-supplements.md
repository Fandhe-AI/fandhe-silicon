# 能力の問合せの共通の規則（TASK-273）の今の値の補い

[capability-query-rules.md](capability-query-rules.md) の「今の値の補い」の節を、1 ファイルの大きさの上限のために主題で分けて移した。節の本文は原文のまま。本文の「冒頭の表」「記録時点の表と既存の節」などが指す節は、capability-query-rules.md の節を指す。「本書」は分ける前の 1 つの頁を指す。

## 今の値の補い（base 48025c6）

上の「本リポの現状」の表の「能力の差し込み」の行は、`CapabilityQueryFails` と `CapabilityInsufficient` の 2 つの筋書きを挙げている。記録時点の文で、書き換えていない。いまの `FaultScript` は 8 種類で、能力の問合せに働く筋書きは 3 つである。問合せに働く筋書きのうち増えたのは `CapabilityOverride { feature, query }` で、対象の機能の `query` は `query.level`、`query_ex` は渡した `query` の値を、内側を呼ばずに返す。ほかの機能は内側へ渡す。

| 項目 | 今の値 | 確かめ方 |
| ---- | ------ | -------- |
| 所在 | `crates/core/src/fault/decorator.rs:70` の定義、`:308`（`query`）と `:323`（`query_ex`）の分岐。`Capabilities for FaultInjecting<D>` の rustdoc は `:291` から | `git grep -n -e CapabilityOverride -- crates/core/src` |
| 公開テスト | `crates/core/tests/fault_decorator_capability_override.rs`（`override_returns_the_given_query_for_the_target_key`・`override_passes_other_keys_to_inner`・`override_passes_every_interception_to_inner`。3 passed） | `cargo test -p fandhe-silicon-core --features fault-injection --test fault_decorator_capability_override` |
| 全ての差し込みとの組 | `crates/core/tests/fault_parts_matrix.rs`（6 passed） | `cargo test -p fandhe-silicon-core --features fault-injection --test fault_parts_matrix` |
| `Capabilities` を実装する型 | 数は変わらない（`FaultInjecting<D>` が筋書きで分岐する） | `git grep -n -E 'impl.* Capabilities for' -- crates wasm` |

所在の詳細は [contract-fault-injection](contract-fault-injection.md) の「能力の問合せの値の差し替え」の節にある。

## 今の値の補い（base 3e32680）

記録時点の表と既存の節は書き換えない。以下は base `3e32680` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 冒頭の表の「依存の承認」の行 | 記録は `crates/contract` の macOS 向けの 4 件だけ → 記録は `crates/contract` の 5 件（macOS 向けの `objc2` 系 4 件と、wasm32 以外向けの `cudarc` 1 件）。`fandhe-silicon-core` を `used_by` に持つ記録は 0 件のまま | `grep -c '^\[\[approval\]\]' deps-approved.toml`（5 が返る）、`grep -c '^used_by = .*fandhe-silicon-core' deps-approved.toml`（0 が返る） |
| 「依存の承認の件数の現状」の節の `grep -c '^\[\[approval\]\]'` の行 | 4 が返る（4 件は `crates/contract` を `used_by` に持つ macOS 向けの `objc2` 系）→ 5 が返る（`objc2` 系 4 件に、wasm32 以外向けの `cudarc` の 1 件が加わった。5 件とも `used_by` は `fandhe-silicon-contract`） | `grep -c '^\[\[approval\]\]' deps-approved.toml`、`grep -c '^name = "objc2' deps-approved.toml`（4 が返る）、`grep -n -A3 '^name = "cudarc"' deps-approved.toml` |

## 今の値の補い（base 1417dc5）

記録時点の表と既存の節は書き換えない。以下は base `1417dc5` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 冒頭の表の「背後実装の実装」の行の「`crates/contract`・`exec`・`upper`・`wasm/` には 0 件」と、「完了の条件の確かめ」の C3 の行の「`contract`・`exec`・`upper`・`wasm/` は 0 件」 | `contract`・`exec`・`upper`・`wasm/` は 0 件 → `crates/contract/src/backend_cuda.rs`（1534 行目 `impl Capabilities for CudaDevice`）と `crates/contract/src/backend_metal.rs`（2042 行目 `impl Capabilities for MetalDevice`）に 1 件ずつの計 2 件。`crates/exec` は `src/denormal_tests.rs`・`tests/common/mod.rs` の 2 件、`crates/upper` は `tests/common/mod.rs` の 1 件。`wasm/` は 0 件のまま | `git grep -n -E 'impl.* Capabilities for' -- crates wasm`（`crates/core/tests/` 以外の行） |
| C3 の行の「`core` の `src/` に 2 件」 | 2 件（`CapabilityTable`・`FaultInjecting<D>`）→ `crates/core/src/` の行は 9 行。`capability_rule.rs`・`fault/decorator.rs` のほかに、`stub_device.rs`（1128 行目）、`texture_format_features.rs`（463 行目）、`texture_format_query_check.rs`（295・355・444 行目の 3 件に、86 行目の `///` の例の行）、`capability.rs`（158 行目の `///` の例の行）がある | `git grep -n -E 'impl.* Capabilities for' -- crates/core/src` |

## 今の値の補い（base 1dcd7241）

記録時点の表と既存の節は書き換えない。以下は base `1dcd7241` に非対応の理由の値 `ProvidedBySameGpu` を足した後の今の値（TASK-1227。[cuda-vulkan-external-memory-query](cuda-vulkan-external-memory-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「本リポの現状」の表の「非対応の理由」の行 | 3 値 → 4 値（`ProvidedBySameGpu { backend }` を足した）。`#[non_exhaustive]` は同じ | `grep -n -A 40 'pub enum UnsupportedReason' crates/core/src/error.rs` |
| 戻り値の検査（`check_query`・`check_query_ex`） | 検査の関数は変えていない。`capability_rule_check.rs` の理由の一覧が 3 値 → 4 値 | `cargo test -p fandhe-silicon-core --features test-support --test capability_rule_check` |
