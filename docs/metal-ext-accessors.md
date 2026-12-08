# Metal の背後実装の拡張アクセサ（TASK-195）の所在と本リポの現状

TASK-195 の作業のうち、Metal の device が返す 4 つの拡張アクセサの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-195。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験のファイル | `crates/contract/tests/backend_metal_hooks.rs`。公開の `Device` の口だけを呼ぶ | 下の「確かめ方」 |
| feature の組 | `backend-metal`・`ext-interop`・`fault-injection`・`artifact-inspection`（`crates/contract/Cargo.toml` の `[[test]]` の `required-features`） | `git grep -n -A2 'name = "backend_metal_hooks"' -- crates/contract/Cargo.toml` |
| 上書きの場所 | `crates/contract/src/backend_metal.rs` の `impl Device for MetalDevice` | `git grep -n "impl Device for MetalDevice\|fn fault_hooks\|fn artifact_hooks" -- crates/contract/src/backend_metal.rs` |

## 4 つのアクセサの返り

| アクセサ | 返り | 上書き | 裏の feature |
| -------- | ---- | ------ | ------------ |
| `external_interop()` | `None` | なし（`Device` の既定） | `ext-interop` |
| `physical_gpu_id()` | `None` | なし（`Device` の既定） | `ext-interop` |
| `fault_hooks()` | `Some` | `impl Device for MetalDevice` が自身を返す | `fault-injection` |
| `artifact_hooks()` | `Some` | `impl Device for MetalDevice` が自身を返す | `artifact-inspection` |

## device の要る試験（1/2）

`metal_device_reports_the_four_extension_accessors_through_dyn_device` が、`MetalDeviceProvider::request`（`Profile::ComputeOnly`・`DeviceOwnership::ProductIndependent`）で得た `Box<dyn Device>` に 4 つの返りを照らす。
`#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付けている。

feature ごとの既存の試験との対応:

| ファイル | 試験 | 照らす返り |
| -------- | ---- | ---------- |
| `backend_metal_ext_interop.rs` | `metal_device_reports_no_interop_and_no_physical_gpu_id` | `external_interop()`・`physical_gpu_id()` が `None` |
| `backend_metal_fault.rs` | `fault_hooks_are_present_and_the_loss_moves_the_generation_once` | `fault_hooks()` が `Some` |
| `backend_metal_artifact_errors.rs` | `a_metallib_that_cannot_be_loaded_is_rejected_with_the_metallib_kind`・`a_bad_archive_is_binary_archive_and_a_missing_entry_is_compute_pipeline_kind` | `artifact_hooks()` から hooks を取る |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,ext-interop,fault-injection,artifact-inspection --test backend_metal_hooks -- --list
cargo test -p fandhe-silicon-contract --features backend-metal,ext-interop,fault-injection,artifact-inspection --test backend_metal_hooks -- --ignored
```

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-195。ポインタのみ）。

時点のコミット: `c49da94b`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 新しい試験が `--list` の対象になる | `cargo test -p fandhe-silicon-contract --features backend-metal,ext-interop,fault-injection,artifact-inspection --test backend_metal_hooks -- --list`（Linux では `#![cfg(target_os = "macos")]` により 0 件） | 下の (1) の行、終了コード 0 |
| 2 | macOS 向けの型検査と lint | `cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal,ext-interop,fault-injection,artifact-inspection -- -D warnings` | 終了コード 0 |
| 3 | macOS の CI で `#[ignore]` として扱われる | 下の CI の run の `make verify + build-profiles (macos-latest)` のログ | 下の (3) の行 |
| 4 | `impl Device for MetalDevice` の上書き 2 つ | `git grep -n "impl Device for MetalDevice\|fn fault_hooks\|fn artifact_hooks" -- crates/contract/src/backend_metal.rs` | 下の (4) の行 |
| 5 | unsafe の個数の試験が変わらない | `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count`、`git diff --name-only 3db43f0a^ 3db43f0a -- crates/contract/src` | 試験は終了コード 0。差分のファイルは無し |
| 6 | 依存の差が無い | `git diff --name-only 3db43f0a^ 3db43f0a -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/core/Cargo.toml`、`git diff -U0 3db43f0a^ 3db43f0a -- crates/contract/Cargo.toml`、時点のコミットで `make deps-check` | 差分のファイルは `crates/contract/Cargo.toml` だけで、足した行は下の (6)。`make deps-check` は終了コード 0 |
| 7 | CI | 1/2 のマージの commit `3db43f0aa880cf0f8267e8b96f79db3eeb67ed46` を祖先に持つ main の push の run `48050744296`（`gh run view 48050744296 --json event,headBranch,headSha,conclusion`、`git merge-base --is-ancestor 3db43f0aa880cf0f8267e8b96f79db3eeb67ed46 6dd3161ff28fb30183f734d81f7d4dfa7d93ef1a`） | event は `push`、headBranch は `main`、headSha は `6dd3161ff28fb30183f734d81f7d4dfa7d93ef1a`、conclusion は `success`。`git merge-base --is-ancestor` は終了コード 0 |

(1)

```text
0 tests, 0 benchmarks
```

(3)

```text
test metal_device_reports_the_four_extension_accessors_through_dyn_device ... ignored, touches the Metal device; run only in a dedicated device session
```

(4)

```text
crates/contract/src/backend_metal.rs:12503:    impl Device for MetalDevice {
crates/contract/src/backend_metal.rs:12523:        fn fault_hooks(&self) -> Option<&dyn FaultHooks> {
crates/contract/src/backend_metal.rs:12528:        fn artifact_hooks(&self) -> Option<&dyn ArtifactHooks> {
```

(6)

```text
+[[test]]
+name = "backend_metal_hooks"
+required-features = ["backend-metal", "ext-interop", "fault-injection", "artifact-inspection"]
+
```
