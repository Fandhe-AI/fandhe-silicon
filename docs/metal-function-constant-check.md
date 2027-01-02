# Metal の必須の function constant の検査（TASK-490）の所在と本リポの現状

Metal の背後実装が、関数の必須の function constant が渡されているかを照らす部分の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-490。ポインタのみ）。private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 判定の部品 | 非公開の純粋な関数 `check_required_function_constants(kind, declared, provided)`。Metal にも device にも触れず、足りない必須の番号があれば `ArtifactRejected { kind, reason }` を返す | `grep -n 'fn check_required_function_constants' crates/contract/src/backend_metal.rs` |
| 足りない番号の算出 | `missing_required_constants`（小さい順・重複なし） | `grep -n 'fn missing_required_constants' crates/contract/src/backend_metal.rs` |
| 理由の文 | `missing_required_reason` | `grep -n 'fn missing_required_reason' crates/contract/src/backend_metal.rs` |
| 宣言の読み出し | `imp` の `declared_function_constants`。関数の `functionConstantsDictionary` を（番号, 必須か）の並びにする読み取りだけの関数 | `grep -n 'fn declared_function_constants' crates/contract/src/backend_metal.rs` |
| MSL の経路 | `compile_function_of` が kind `"msl"` で部品を呼ぶ（関数の種類の照らしの後、特殊化の前） | `grep -n 'fn compile_function_of' crates/contract/src/backend_metal.rs` |
| metallib の経路 | `metallib_function` が kind `"metallib"` で部品を呼ぶ（パイプライン状態の作成の前）。`PipelineInput::Metallib` と、feature `artifact-inspection` の `create_pipeline_checked_from_metallib` が通る | `grep -n 'fn metallib_function' crates/contract/src/backend_metal/imp/metallib_input.rs` |
| Linux の試験の module | `precheck_tests`（どの OS でも流れる） | `grep -n 'mod precheck_tests' crates/contract/src/backend_metal.rs` |
| device の要る試験 | `imp::device_tests::required_constant_precheck` | `grep -n 'mod required_constant_precheck' crates/contract/src/backend_metal.rs` |

## 振る舞い

- 必須（`required` が真）の定数の番号が渡されていなければ拒む。必須でない宣言と、宣言に無い番号の指定は咎めない。
- 拒否は `ContractError::ArtifactRejected`。kind は MSL の入力が `msl`、metallib の入力が `metallib`。reason は `required function constant at index N was not provided`（複数なら `index 0, 3` のように小さい順・重複なし）。
- MSL の compute の経路の順は、入力の検査 → コンパイル → 入口名 → 関数の種類（compute の関数でなければ kind `msl`）→ 必須の定数の検査 → 特殊化 → パイプライン状態の作成。描画の経路は、関数の種類を特殊化の後に段の種類と照らす。
- ファイルのパスを受ける口の順は、ロスト → slot・宣言・パスの検査 → 読み込み → 入口名 → 関数の種類（compute の関数でなければ kind `metallib`）→ 必須の定数の検査 → reflection → 宣言との照らし → 表へ置く。バイト列を受ける口（[metal-metallib-input](metal-metallib-input.md)）も、読み込みから必須の定数の検査までが同じ順。どちらも定数を受けないので、渡した番号は空として照らす。
- 拒んだ呼び出しは handle を発行せず、パイプラインの表を変えない。同じ引数で呼び直しても同じ値を返す。

## 試験

device に触らない `precheck_tests` の 3 本。

```text
cargo test -p fandhe-silicon-contract --features backend-metal --lib precheck_tests::required_constant_check
```

| 試験 | 入力と期待 |
| ---- | ---------- |
| `required_constant_check_rejects_a_missing_required_index_for_msl_and_metallib` | 必須の番号が足りないとき、kind が `msl`・`metallib` のどちらでも `ArtifactRejected` で、reason が `missing_required_reason` の出力と等しい |
| `required_constant_check_passes_optional_provided_and_empty_declarations` | 任意だけの宣言・必須が全部渡された宣言・宣言に無い番号・空の宣言は `Ok` |
| `required_constant_check_lists_missing_indexes_once_in_ascending_order` | 足りない番号が複数のとき、小さい順で重複なしの reason |

`compile_function` を通す既存の試験（`specialized_msl_missing_a_required_constant_is_artifact_rejected`・`msl_with_a_required_constant_is_artifact_rejected`）も同じ部品を通る。

device の要る試験（`required_constant_precheck`・2 本。どちらも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付き。metallib は `xcrun` で作る）。

| 試験 | 期待 |
| ---- | ---- |
| `a_required_function_constant_in_a_metallib_is_rejected_before_the_pipeline_state` | 必須の定数 1 個を使う metallib が `ArtifactRejected { kind: "metallib" }`（index 0）で拒まれ、表の件数が変わらない。呼び直しても同じ |
| `metallibs_without_required_constants_still_build` | 定数なしの metallib と、`is_function_constant_defined` で守った定数だけの metallib は `Ok` で、表の件数が 1 ずつ増える |

## 実行時に受けた GEMM の入口の定数なしの入力の試験（2/3）

実行時に受ける `gemm_simdgroup_tiled`（f32）と `gemm_simdgroup_tiled_f16`（f16）を、function constant を渡さない MSL の入力で `create_pipeline` に渡し、同じプロセスで拒否が返ることを確かめる。

| 項目 | 値 |
| ---- | -- |
| module | `metal_g9_device_tests::function_constant_precheck` |
| cfg | ファイルは `test`・`backend-metal`・`test-support`。device の部分（`on_device`）は macOS と `native-blocking-wait` |
| 所在の探し方 | `grep -n 'mod function_constant_precheck' crates/contract/src/metal_g9_device_tests.rs` |

device に触らない試験（2 本）。

```text
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_g9_device_tests::function_constant_precheck
```

| 試験 | 入力と期待 |
| ---- | ---------- |
| `unspecialized_inputs_pass_the_g9_entry_names_through` | f32・f16 の起動の形から作った `Msl`・`MslWithOptions`（`Safe`）の入力の入口名が、それぞれの入口名と等しく、ソースがそのまま渡る。`MslSpecialized` の定数は起動の形の並びと同じ |
| `missing_required_reason_shape_is_recognized` | `required function constant at index N was not provided`（番号が複数でも）は真。別の文と空の文字列は偽 |

device の要る試験（2 本。どちらも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付き）。

```text
FANDHE_SILICON_KERNEL_MANIFEST=<一覧の絶対パス> FANDHE_SILICON_KERNEL_DIR=<ソースのディレクトリ> \
  cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,test-support --lib -- --ignored --test-threads=1 metal_g9_device_tests::function_constant_precheck
```

| 試験 | 期待 |
| ---- | ---- |
| `unspecialized_gemm_f32_is_rejected_in_process_then_specialized_builds` | 定数なしの `Msl` が `ArtifactRejected { kind: "msl" }` で拒まれ、reason は `required function constant at index` で始まり `was not provided` で終わる。続けて同じ device で定数を渡した `MslSpecialized` は `Ok`。定数なしの `MslWithOptions`（`Safe`）も同じ拒否 |
| `unspecialized_gemm_f16_is_rejected_in_process_then_specialized_builds` | f16 の入口で同じ |

環境変数が無いときは `kernel setup failed: manifest: ...` の固定の文で失敗する。

## 完了の条件の確かめ（TASK-490）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-490。ポインタのみ）。

時点のコミット: `a5bac366`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 判定の部品の純粋な試験 | `cargo test -p fandhe-silicon-contract --features backend-metal --lib precheck_tests::required_constant_check` | 下の (1) の行、終了コード 0 |
| 2 | 入力の組み立ての純粋な試験 | `cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_g9_device_tests::function_constant_precheck` | 下の (2) の行、終了コード 0 |
| 3 | device の要る試験の印 | `required_constant_precheck` の module と `function_constant_precheck::on_device` の module の範囲の `#[ignore` の行 | 各 2 行（下の (3)） |
| 4 | metallib の経路の行の順 | `create_pipeline_checked_from_metallib` の本体の `grep -n` | `newFunctionWithName`、`check_required_function_constants`、`reflect_function` の順（下の (4)） |
| 5 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count` | 下の (5) の行、終了コード 0 |
| 6 | 依存 | `make deps-check`、1/3・2/3 の squash（`6016b7d6`・`2acef37a`）それぞれの `crates/contract/tests`・`Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/*/Cargo.toml` の差 | `make deps-check` は終了コード 0。差は 2 つの squash とも 0 件 |
| 7 | CI | main の push の run | run 48006170465（headSha `8dfdbf43becb4967b47a23dfb89a11397b9f68cb`、`2acef37a` を祖先に持つ）の全ジョブが success |

(1)（ローカル、時点のコミット）

```text
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 327 filtered out; finished in 0.00s
```

(2)（ローカル、時点のコミット）

```text
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 462 filtered out; finished in 0.00s
```

(3) `#[ignore` の行（ローカル、時点のコミット。`crates/contract/src/backend_metal.rs` の `required_constant_precheck` と `crates/contract/src/metal_g9_device_tests.rs` の `on_device`）

```text
backend_metal.rs:15808:            #[ignore = "touches the Metal device; run only in a dedicated device session"]
backend_metal.rs:15833:            #[ignore = "touches the Metal device; run only in a dedicated device session"]
metal_g9_device_tests.rs:1611:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
metal_g9_device_tests.rs:1618:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
```

macOS のジョブ（run 48006170465 の `make verify + build-profiles (macos-latest)`）のログで、同じ 4 本が ignored と数えられた行。`--ignored` は付けていない。

```text
test backend_metal::imp::device_tests::required_constant_precheck::a_required_function_constant_in_a_metallib_is_rejected_before_the_pipeline_state ... ignored, touches the Metal device; run only in a dedicated device session
test backend_metal::imp::device_tests::required_constant_precheck::metallibs_without_required_constants_still_build ... ignored, touches the Metal device; run only in a dedicated device session
test metal_g9_device_tests::function_constant_precheck::on_device::unspecialized_gemm_f16_is_rejected_in_process_then_specialized_builds ... ignored, touches the Metal device; run only in a dedicated device session
test metal_g9_device_tests::function_constant_precheck::on_device::unspecialized_gemm_f32_is_rejected_in_process_then_specialized_builds ... ignored, touches the Metal device; run only in a dedicated device session
```

(4) `create_pipeline_checked_from_metallib`（`crates/contract/src/backend_metal.rs` の 13380 行から）の本体の行の順（コードの行の順）

```text
13399:                .newFunctionWithName(&NSString::from_str(entry_point))
13404:            check_required_function_constants(
13406:                &declared_function_constants(&function),
13409:            let (state, reflection) = self.reflect_function(&function)?;
```

(5)（ローカル、時点のコミット）

```text
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
```
