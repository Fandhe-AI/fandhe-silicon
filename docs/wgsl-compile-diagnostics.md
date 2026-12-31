# WGSL の診断の一覧（TASK-1621）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/compile_diagnostics.rs` |
| 公開のパス | `fandhe_silicon_core::wgsl`。feature `wgsl` の裏（`wgsl/mod.rs` の `pub use compile_diagnostics::{compile_diagnostics, compile_diagnostics_for_slots}`） |
| 統合試験 | `crates/core/tests/wgsl_compile_diagnostics.rs`（`crates/core/Cargo.toml` の `[[test]]`、feature `wgsl` が要る） |
| 署名 | 引数は `source`・`entry_point`・`bindings`・`constants`・`capabilities`・`backend` の順。戻りは `Result<Vec<CompileDiagnostic>, ContractError>`。`compile_diagnostics_for_slots` は `bindings` の代わりに `slots`（`u32` の列） |

## 返す値

| 場合 | 返し |
| ---- | ---- |
| `validate_compute` が通る | `Ok` の空の一覧 |
| `validate_compute` が拒否する（`to_contract_error()` が `ArtifactRejected`） | `Ok` で、`ValidationFailure::into_diagnostics()` の一覧をそのまま。重大度 `Error` の 1 件。位置は検証が付けたとおりで、存在しない入口点名などでは `location` が `None` |
| 名前に NUL | `Err(ContractError::InvalidArgument(_))` |
| `backend` が `BackendKind::Cuda` で、描画の段（`@fragment` 等）の関数名を指す | `Err(ContractError::Unsupported { .. })` |

- `validate_compute` を同じ引数で 1 回だけ呼ぶ。device を使わない純粋な関数
- `BackendKind` を替えても、上の `Cuda` の場合を除いて結果は同じ
- 一覧の先頭を `artifact_rejected` に当てた値は、`validate_compute(..)` の `Err` の `to_contract_error()` と等しい

`compile_diagnostics_for_slots` は `validate_compute_for_slots` を同じ引数で 1 回だけ呼ぶ。通れば空の一覧、`ArtifactRejected` は `Ok` の 1 件、名前の NUL は `Err(InvalidArgument)`。受けない束縛と、`Cuda` で指した描画の段の名前は `Err(Unsupported)` で、`op` は `compile_diagnostics`。受けない束縛が `binding_array` で要素の機能が足りない場合は `ArtifactRejected` なので、`Ok` の 1 件（[wgsl-validation](wgsl-validation.md) の「束縛と上限」）。

## Metal の背後実装（TASK-496 の 4/5）

`crates/contract/src/backend_metal.rs` の `compile_diagnostics` は、`Wgsl` の入力をロスト、入口名の NUL、`slots` の重複、検証の順に照らす（`wgsl_diagnostics` が `compile_diagnostics_for_slots` を呼ぶ）。
Metal の API と WGSL を MSL にする変換の口は呼ばず、パイプラインを作らない。製品のビルドでも同じ。

| 条件 | 値 |
| ---- | -- |
| ロスト | `DeviceLost` |
| 入口名の NUL・`slots` の重複 | `InvalidArgument` |
| 検証の拒否 | `Ok` の一覧（`Error` の診断） |
| 受けない束縛 | `Unsupported { op: "compile_diagnostics", backend: Metal }`。機能の足りない `binding_array` は `Ok` の一覧 |
| 検証を通る | `Ok` の空の一覧 |

| 試験 | 置き場 | device |
| ---- | ------ | ------ |
| `wgsl_is_validated_in_order` | `backend_metal.rs` の `mod compile_diagnostics_parts_tests` | 不要 |
| `backend_metal_wgsl_diagnostics_return_before_the_compilation` | `crates/contract/tests/backend_metal_no_recording.rs` | 不要 |
| `wgsl_diagnostics_compile_nothing` | `backend_metal.rs` の `mod imp` の `device_tests::wgsl_input` | 要る（`#[ignore]`） |
| `empty_wgsl_returns_one_error` と、`lost_device_returns_device_lost` の `wgsl` の行 | `crates/contract/tests/backend_metal_compile_diagnostics.rs` | 要る（`#[ignore]`） |

## 試験

統合試験は 10 件。能力の値は試験の中のスタブ。

| 試験 | 入力と返し |
| ---- | ---------- |
| `accepted_sources_give_empty_list` | 通るソースは空の一覧 |
| `rejections_are_single_error_equal_to_validation` | 拒否は重大度 `Error` の 1 件で、検証が返す診断と等しい |
| `rejection_list_agrees_with_artifact_rejected_value` | 一覧の先頭が `ArtifactRejected` の値と合う |
| `results_are_identical_across_backends` | `BackendKind` を替えても結果が同じ |
| `invalid_arguments_are_errors_not_lists` | NUL を含む名前は `Err(InvalidArgument)` で、一覧にならない |
| `render_stage_name_is_list_except_on_cuda` | 描画の段の名前は一覧を返し、`Cuda` だけ `Err(Unsupported)` |
| `messages_are_short_ascii_and_do_not_echo_names` | メッセージは短い ASCII で、渡した名前を載せない |
| `slot_diagnostics_list_and_argument_error` | 番号の列の入口は、通れば空、拒否は検証と同じ 1 件、NUL は `Err` |
| `slot_diagnostics_unsupported_names_the_diagnostics_op` | 受けない束縛と `Cuda` の描画の段の名前は `op` が `compile_diagnostics` の `Err` |
| `set_diagnostics_keeps_the_pipeline_op` | `compile_diagnostics` の `Cuda` の描画の段の名前は `op` が `create_pipeline` |

module の中の単体試験は 6 件、`wgsl::compile_diagnostics` の doctest は 2 件。

## 完了の条件の確かめ

下の値は、`343ef4f3c5c627b9adbee55e779ac4ff8fa8683e`（`origin/main`）で取った出力。private spec 側の記録に従う（ポインタのみ）。

### 所在

`git log --oneline <base> --grep='TASK-1621'` は 2 件: `6e797df9`（2/4、#22713）・`2ab725ee`（3/4、#22720）。

| 引き方 | 件数 |
| ------ | ---- |
| `git grep -nE '^ *pub fn compile_diagnostics\b' <base> -- crates/core/src/wgsl/compile_diagnostics.rs` | 1 |
| `git grep -n 'pub use compile_diagnostics::' <base> -- crates/core/src/wgsl/mod.rs` | 1 |

### 試験

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features wgsl --test wgsl_compile_diagnostics` | 7 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::compile_diagnostics` | 6 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features wgsl --doc compile_diagnostics`（`wgsl::compile_diagnostics` の 1 件を含む。ほかの 1 件は `ComputeOps::compile_diagnostics`） | 2 | 0 | 0 |

### `#[ignore]`

`git show <base>:<f> | grep -cE '^[[:space:]]*#\[ignore'` は、`crates/core/src/wgsl/compile_diagnostics.rs`・`crates/core/tests/wgsl_compile_diagnostics.rs` のどちらも 0。2 件の squash で `#[ignore` の行の増減は 0。

### 依存と unsafe

各 squash の `git show --format= -U0 <sha> -- crates` で、変更行（`---`・`+++` を除く）のうち `unsafe` を含む行は 2 件とも 0。`Cargo.lock`・`deps-approved.toml`・`Cargo.toml` の `[dependencies]` の行の増減も 2 件とも 0。`[[test]]` の追加は 3/4 の `crates/core/Cargo.toml` の 1 項目だけ。

### CI の run

3/4（`2ab725ee`）を祖先に持つ main の push の CI で success の run は 50861140159（head `343ef4f3`）。3/4 自身の head の run 50856115995 は cancelled。
