# Metal の成果物キャッシュの照らしの試験（TASK-503）の所在と、本リポの現状の事実

Metal の binary archive と metallib を core の成果物キャッシュ（`CacheStore`・`Ledger`）に通す試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

private spec 側の記録に従う（ポインタのみ。TASK-503）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| キャッシュの入れ物・エントリ・台帳 | `crates/core/src/artifact_cache.rs`。[artifact-cache-check](artifact-cache-check.md) |
| Metal のキーの組み立て | `crates/contract/src/backend_metal.rs` の `metal_cache_key`。[pipeline-cache-key](pipeline-cache-key.md) |
| 入力のケース | `fandhe_silicon_core::parity::case_inputs` の `CaseId::E2`（Relu） |
| 試験 | `crates/contract/src/metal_cache_check_device_tests.rs`（契約の crate の単体試験のビルドの中の module） |

## 試験の枠と device に触らない部品（1/8）

module は `crates/contract/src/lib.rs` で、単体試験のビルドの `backend-metal`・`artifact-inspection`・`native-blocking-wait`・`test-support` の feature の組で有効になる。

部品:

| 部品 | 動き |
| ---- | ---- |
| `relu_input`・`input_bytes`・`expected_bytes` | `CaseId::E2` の入力と、`reference()` の出力をネイティブのバイト列にしたもの。形が違えば固定の英語の `PartError` |
| `break_bytes` | 長さを保ち、元と違う列を返す。ASCII に限らない。空は `None` |
| `rewritten` | `compiler_version`・`target`・`driver_version` の 1 欄だけを書き換えたキー |
| `hex` | 2 桁の小文字の 16 進 |
| `cache_line`・`output_line`・`driver_line` | 標準出力の行の組み立て。パス・PID・環境変数の中身は含めない |

試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `breaking_keeps_the_length_and_changes_the_bytes` | 長さ 1〜16 と大きめの長さで、長さが同じで元と違う。全 0 の入力で ASCII の外のバイトが出る。空は `None` |
| `rewriting_one_field_changes_only_that_field_of_the_key` | 3 欄それぞれで書き換えたキーは元と違い、その欄だけを戻すと元と等しい。`compiler_version` は `u64::MAX` で 0 に回る。`target` は `metal-msl`・`metal-metallib` と違う。`driver_version` は `None` でも `Some` になる |
| `the_expected_bytes_are_the_reference_of_the_relu_case` | 期待のバイト列が `CaseId::E2.reference()` の f32 の列のネイティブのバイト列と同じで、入力と要素数が等しい |
| `the_output_lines_have_fixed_wording` | 経路・段・`load` の結果の全組で行の字句が固定。`hex` と `driver_version` の行の値 |

## archive の破損の拒否と作り直し（2/8）

同じファイルの `relu_route` module に、Relu の archive をキャッシュに通す部品と試験を足している。device に触る部分は macOS のビルドだけの `device` module にある。

部品:

| 部品 | 動き |
| ---- | ---- |
| `relu_plan` | `CaseId::E2` の入力から、`metal_options_parity_device_tests` の `plan` で宣言・定数・起動の形を作る。カーネルのソースと入口名も同じ module の `Kernel::Relu` から使う |
| `check_base_key` | `Safe` の `MslWithOptions` のキーが、`metal_cache_key` の組み立てどおり（`compiler_id`・`target`・`options_hash`・`source_hash`・`specialization_hash`・`bounds_checked`・`driver_version`）かを照らす。違う欄は固定の英語の文言で返し、値は含めない |
| `require_no_shader_validation` | 親の環境に `MTL_SHADER_VALIDATION` があれば固定の文言で失敗にする。値は出さない |
| `device` の `Counts`・`ScratchDir` | 拒否の回数・作り直しの回数・背後実装へバイト列を渡した回数の数え上げと、`Drop` で消える一時ディレクトリ |
| `load_and_run` | `CacheStore::load` が `Hit` なら、バイト列を `Ledger::record` に通し、一時ファイルに書いて `create_pipeline_checked_from_archive_path` で作り、`dispatch_checked` で投入して出力を返す。`Rejected` では背後実装を呼ばず、拒否の回数だけ増やす |

device に触らない試験:

| 試験 | 照らす値 |
| ---- | -------- |
| `the_relu_kernel_has_the_expected_entry` | 入口名が `relu_f32` で、ソースが入口名を含む |
| `the_relu_plan_declares_two_buffers_and_one_constant` | layout は `[0, 1, 2]`。slot 0・1 は f32 で `[len]`、slot 2 は u32 の `[1]`。stride は 1、alignment は 4。定数は `len` の u32 のネイティブのバイト列で、起動は groups `[ceil(len/64), 1, 1]`・threads `[64, 1, 1]` |
| `the_base_key_check_accepts_the_assembled_key_and_rejects_each_changed_field` | 組み立てどおりのキーを通し、7 つの欄をそれぞれ変えたキーを拒む |
| `the_shader_validation_check_rejects_a_set_variable_with_fixed_wording` | 未設定は通り、設定されていれば値によらず同じ文言で拒む |

device の要る試験（ignore の属性付き）は、2/8 の 1 本、`a_broken_archive_entry_is_rejected_and_the_rebuilt_one_runs_the_same`:

1. device のキーに `check_base_key` を通し、基準の archive を入れて実行する。出力は `CaseId::E2.reference()` のバイト列と同じで、台帳は 1 件。
2. 同じキー・元の SHA-256 のまま、長さを保ってバイトを変えたエントリに替える。`load` は `Rejected(HashMismatch)`。拒否 1・渡した数 1・台帳 1 件のまま。
3. archive を 1 回作り直して入れ直し、`load` の `Hit` を台帳に通して実行する。出力は参照と同じ。拒否 1・作り直し 1・渡した数 2・台帳 2 件で、壊したバイト列の SHA-256 は台帳に無く、元の SHA-256 は台帳にある。

標準出力には `cache route=archive step=<段> load=<結果> ...` の行と、`cache output route=archive bits=...` の行を出す。段の語は、基準が `base`、壊したエントリの拒否と作り直しの後の実行が `broken`。

## archive のキーの 3 欄の書き換えの拒否と作り直し（3/8）

`device` module に、`a_rewritten_key_field_is_rejected_and_the_rebuilt_one_runs_the_same`（ignore の属性付き）を足している。書き換えは 1/8 の部品 `rewritten` を使い、段の語は `rewritten-compiler_version`・`rewritten-target`・`rewritten-driver_version`。

欄ごとに新しい入れ物・台帳・数え上げを作り、次を行う。

1. 書き換えたキーで基準の archive のバイト列を入れる。device のキーでの `load` は `Rejected(KeyMismatch)`。拒否 1・渡した数 0・台帳 0 件。
2. archive を 1 回作り直し、device のキーで入れ直す。`load` は `Hit` で、台帳に通して実行する。出力は `CaseId::E2.reference()` のバイト列と同じ。渡した数 1・台帳 1 件・拒否 1・作り直し 1。

## 数学モードの変更の拒否と取り違えの無さ（4/8）

`device` module に、補助 2 つと `a_math_mode_change_changes_only_the_options_hash_and_selects_its_own_archive`（ignore の属性付き）を足している。

補助:

| 補助 | 動き |
| ---- | ---- |
| `build_archive_in_mode` | 数学モードを引数に取って archive を作り、バイト列を返す |
| `load_only` | `CacheStore::load` の結果の行を出し、`Hit` ならキーとバイト列を返す。背後実装へは渡さず、台帳にも通さない |

試験の手順:

1. `Safe` のキーと `Fast` のキーを device から取る。違いは `options_hash` だけで、`Fast` の値は `math_mode=Fast` の SHA-256 から作る。
2. `Safe` の archive だけを入れた入れ物で、`Fast` のキーの `load` は `Rejected(KeyMismatch)`。拒否 1・渡した数 0・台帳 0 件。
3. `Fast` の archive を 1 回作って入れる。`Fast` のキーの `load` は `Fast` のバイト列、`Safe` のキーの `load` は `Safe` のバイト列の `Hit`。
4. 終わりは拒否 1・作り直し 1・渡した数 0・台帳 0 件。

`Fast` の archive はパイプラインの作成に渡さず、実行しない。標準出力の段の語は `options-fast`。

## options_hash から数学モードを落とした組み立ての対照（5/8）

`crates/contract/src/metal_cache_check_device_tests.rs` の末尾に、device に触らない `math_mode_dropped_control` module を足している（Linux でも流れる）。

補助:

| 補助 | 動き |
| ---- | ---- |
| `options_hash_without_math_mode` | `MslWithOptions` なら数学モードを読まない固定の材料の SHA-256 を返す。ほかの入力は `None` |
| `options_hash_with_math_mode` | 製品の `metal_cache_key`（`backend_metal.rs`。`pub(crate)`）を呼び、そのキーの `options_hash` を返す。キーを作れない入力は `None` |
| `key_with` | Relu の `Safe` のキーと同じ欄に、引数の `options_hash` を入れたキーを作る |

試験:

| 試験 | 照らす値 |
| ---- | -------- |
| `the_options_hash_without_the_math_mode_is_the_same_for_safe_and_fast` | 落とした組み立ては `Safe`・`Fast` で等しい。実際の組み立ては 2 値が違い、どちらも落とした値と違う |
| `dropping_the_math_mode_lets_a_fast_entry_through_a_safe_request_and_the_real_key_rejects_it` | 落とした組み立てでは `Fast` のエントリが `Safe` の要求に `verify_entry` と `load` を通る。実際の組み立てでは `KeyMismatch` で拒否し、`Safe`・`Fast` のエントリを入れた後はそれぞれ自分のバイト列の `Hit` |

## metallib の経路（6/8）

`crates/contract/src/metal_cache_check_device_tests.rs` の末尾に device に触らない `metallib_parts` module（Linux でも流れる）を、`relu_route::device` の中にツールチェーンの要る `metallib_route` module を足している。成果物は `xcrun metal` と `xcrun metallib` で作り、キーは試験の側で組み立てる。

部品（`metallib_parts`）:

| 部品 | 動き |
| ---- | ---- |
| `MetallibMath` | `Safe` は `-fmetal-math-mode=safe` を付け、`options_hash` の材料は `fmetal-math-mode=safe`。`Default` はフラグを付けず、材料は `default` |
| `metal_compile_args` | `.air` を作る引数。数学モードのフラグと、`Some` のときの `-mmacosx-version-min=<版>` を足し、最後が `-o` |
| `metallib_key` | `compiler_id` は `metallib`、`target` は `metal-metallib`、`compiler_version` は `xcrun metal --version` の標準出力の SHA-256、`driver_version` は metallib のバイト列の SHA-256 |
| `without_dir` | 失敗の文言から一時ディレクトリのパスを除く |

device に触らない試験:

| 試験 | 照らす値 |
| ---- | -------- |
| `the_metallib_key_follows_the_toolchain_output_and_the_bytes` | 各欄の組み立て。数学モードだけ違うキーは `options_hash` だけが違い、バイト列だけ違うキーは `driver_version` だけが違う |
| `the_compile_arguments_follow_the_math_mode_and_the_minimum_os_version` | コンパイル・link・版の問合せの引数の並び |
| `the_scratch_path_is_removed_from_the_message` | パスの置き換え |

ツールチェーンの要る試験（4 本とも ignore の属性付き。`MTL_SHADER_VALIDATION` が設定されていれば値を出さずに失敗する）:

| 試験 | 手順 |
| ---- | ---- |
| `a_broken_metallib_entry_is_rejected_and_the_rebuilt_one_runs_the_same` | 2/8 と同じ形。破損は `Rejected(HashMismatch)`、作り直しの後は `Hit` で実行し、出力は参照と同じ。台帳 2 件 |
| `a_rewritten_metallib_key_field_is_rejected_and_the_rebuilt_one_runs_the_same` | 3/8 と同じ形。3 欄とも `Rejected(KeyMismatch)`、作り直しの後は `Hit` |
| `a_metallib_math_mode_change_selects_its_own_metallib` | 4/8 と同じ形。数学モードのフラグ無しの metallib は実行しない |
| `a_min_os_rebuilt_metallib_has_another_driver_version_and_is_rejected` | 最小 OS の版を `14.0` にして作り直した metallib のバイト列と `driver_version` が基準と違うことを `assert` する。違わなければ失敗する。基準のエントリだけの入れ物で、その値のキーの `load` は `Rejected(KeyMismatch)`。作り直して入れると `Hit` で実行し、出力は参照と同じ。台帳 2 件・拒否 1・作り直し 1 |

パイプラインは `create_pipeline_checked_from_metallib` で作り、`Hit` のエントリのバイト列を新しいファイルに書いたパスを渡す。標準出力の行の経路の語は `metallib`。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,artifact-inspection,native-blocking-wait,test-support --lib metal_cache_check_device_tests
```

Linux のビルドでは 13 件が通り、`ignored` は 0（`device` module は macOS のビルドだけ）。macOS のビルドでは `device` の試験 7 本が ignore の属性付きで加わる。
