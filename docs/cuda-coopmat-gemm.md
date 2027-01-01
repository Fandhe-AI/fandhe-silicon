# CUDA の協調行列の GEMM の試験（TASK-88）の所在と本リポの現状

TASK-88 の作業のうち、協調行列の GEMM の入力と CPU の参照を作る純粋な部品、カーネルと PTX の検査の部品、`Ptx` の入力での投入と出力の書き出し、書き出した出力の参照との比べの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-88。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 部品と試験 | `crates/contract/src/cuda_coopmat_device_tests.rs`（契約の crate の単体試験のビルドの中の module） | 下の「確かめ方」 |
| 使う共通の部品 | core の `parity` の GEMM の入力・binary16・CPU の参照、`hash` の SHA-256、`ptx_search` の PTX の命令の検索（`MATRIX_MMA_INSTRUCTIONS`・`search`）、`parity` の `special_values`（`compare_f32_with_special_values`）と `tolerance` の `T1`、`sqrt_len_compare`（`reference_gemm_sums`・`compare_sqrt_len_abs_sum`）、`fallback_compare` の `compare_bits_f32` | [parity-tool](parity-tool.md)・[gemm-test-inputs](gemm-test-inputs.md)・[sha256-hash](sha256-hash.md)・[ptx-instruction-search](ptx-instruction-search.md) |

module は `crates/contract/src/lib.rs` で、単体試験のビルドの `backend-cuda`・`native-blocking-wait`・`test-support` の feature の組で有効になる。純粋な部品は device にも NVRTC にも触れない。`device` module は NVRTC（cudarc）を呼び、`Ptx` のパイプラインで投入して出力を書き出す。`compare` module は書き出した出力を読んで参照と比べ、device にも NVRTC にも触れない。`#[ignore]` 付き。

## 入力と参照（1/5）

| 部品 | 振る舞い |
| ---- | -------- |
| 形 | 5 つ（`sq512`・`sq2048`・`sq4096`・`rect4096x1024x4096`・`odd37x41x53`）。番号は並びの位置 0〜4 |
| 種類 | `v1`（乱数）・`v2`（乱数の A に特殊値）・`int`（整数） |
| seed | `GEMM_INPUT_SEED ^ ((形の番号 × 2 + 行列 + 1) << 40)`。行列は A が 0、B が 1。`int` は `+ 1` の代わりに `+ 11` |
| 値 | A（M×K）と B（K×N）を別々の流れから行優先に取る。`v1`・`v2` は `next_signed_unit_f32` |
| int の値 | 絶対値は 32〜63 の整数（`32 + next_u64() の下位 5 ビット`）。A は全部正、B は偶数番の列が正・奇数番の列が負。f16 で正確 |
| int の範囲 | `63 × 63 × K < 2^24` を形ごとに確かめる。超える長さは入力を作らず失敗にする |
| f16 | 最近接偶数で丸める。f32 の写しは f16 を正確に広げた値 |
| v2 | A だけに特殊値を置く。(0,0) は NaN `0x7e00`、(1,1) は +Inf `0x7c00`、(2,2) は −Inf `0xfc00`、行 3 は全要素 −0 `0x8000`、行 4 は全要素 +0 `0x0000`。f32 の写しは置いた後の f16 を広げ直す。B は v1 と同じ。行が 5 未満か列が 3 未満なら拒否 |
| 詰め物 | 行と列を 16 の倍数へ切り上げ、増えた所を `0x0000` で埋める。A は M'×K'、B は K'×N' |
| 取り除き | M'×N' の出力から左上の M×N を取り出す |
| 参照 | v1 と int は `reference_gemm_f32`。v2 は A の行 0〜4 を 5×K×N の GEMM で計算し直して、v1 の参照の先頭 5 行と差し替える |
| 起動の形 | groups は `[N'/16, M'/16, 1]`、threads は `[32, 1, 1]`。寸法だけで求める |
| バイト列 | f32・u16 とも little endian。4 の倍数でない長さは拒否 |
| 行の書式 | `input shape=<形> kind=<v1\|v2\|int> name=<a_f32\|b_f32\|a_f16\|b_f16> len=<要素数> sha256=<64 桁>`、`output shape=<形> kind=<v1\|v2\|int> entry=<入口名> len=<要素数> sha256=<64 桁>` |

積・切り上げ・`u32` への変換は checked で行う。入力・参照・詰め物・語の列の組み立ての確保は `try_reserve_exact` で行い、失敗は値を含まない固定の文言のエラーで返す。バイト列への変換と行の文字列の組み立ての確保は通常の確保で、失敗を返さない。

device に触らない試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `shapes_are_the_five_gate_rows_in_order` | 5 つの形の名前と寸法 |
| `operand_seeds_xor_the_shape_and_operand_number_shifted_by_40` | seed の式と 10 個がすべて異なること、あふれの拒否 |
| `values_are_drawn_row_major_from_one_stream_per_operand` | 長さ、先頭と末尾の値が同じ seed の流れと一致、A と B が別の流れ |
| `f16_rounding_and_f32_copy_round_trip_exactly` | f16 の丸めと f32 の写しの往復 |
| `v2_places_nan_infinities_and_signed_zero_rows_on_a_only` | 特殊値の位置とビット列、B と他の要素が v1 と同じ |
| `v2_rejects_a_shape_with_fewer_than_5_rows_or_3_columns` | 形が小さい・長さ違いの拒否 |
| `padding_rounds_up_to_16_and_fills_zero` | 切り上げ、元の位置の保持、0 埋め、あふれ・長さ違いの拒否 |
| `unpadding_takes_the_top_left_m_by_n` | 左上の取り出しと長さ違いの拒否 |
| `v2_reference_replaces_rows_0_to_4_and_matches_a_full_recompute` | v2 の参照が全体の計算し直しとビットで一致、行 5 以降は v1 と一致 |
| `launch_covers_the_padded_output_with_one_warp_per_16x16_tile` | 形ごとの groups と threads、あふれの拒否 |
| `byte_conversions_are_little_endian_and_reject_a_partial_word` | little endian の並びと往復、端数の拒否 |
| `input_and_output_lines_carry_the_shape_kind_name_len_and_sha256` | 行の欄の並びと 64 桁の小文字の 16 進の sha256 |
| `int_operand_seeds_differ_from_the_random_streams` | `int` の seed の式と、乱数の流れと重ならないこと |
| `int_inputs_are_in_range_exact_in_f16_and_one_sign_per_column` | 値の範囲、f16 で正確なこと、B の符号が列ごとにそろうこと |
| `int_sums_are_exact_below_2_pow_24` | 長さの上限の境目と 5 つの形 |
| `int_reference_is_the_integer_product_in_f32_and_f64` | `odd37x41x53` の f32・f64 の参照が整数の積和と一致 |

## カーネルと PTX の検査（2/5）

| 部品 | 振る舞い |
| ---- | -------- |
| 入口名 | `coopmat_gemm_direct`・`coopmat_gemm_chunked` |
| 引数 | slot 0〜5 は `a`（`__half*`）・`b`（`__half*`）・`c`（`float*`）・`m`・`k`・`n`。`m`・`k`・`n` は 16 の倍数へ詰めた後の寸法 |
| 配置 | 1 block が 1 warp で 16×16 の出力 tile 1 つ。`blockIdx.x` が列、`blockIdx.y` が行の tile。範囲の外の tile は戻る |
| 直接の版 | 1 つの accumulator に k の昇順の 16 刻みで `mma_sync` を積み続ける |
| 小分けの版 | 16 刻みごとに 0 の accumulator へ `mma_sync` した部分和を、要素ごとに累積へ足す |
| NVRTC のオプション | `--gpu-architecture=compute_121`、`--frandom-seed=0x5eed`。探索先は `include_paths` に 1 つだけ渡す |
| 探索先 | 環境変数 `FANDHE_CUDA_INCLUDE_DIR`。空・無しは `Missing`、UTF-8 でなければ `NotUnicode`、絶対パスでなければ `NotAbsolute`、ディレクトリでなければ `NotADirectory`、`mma.h` が通常のファイルとして無ければ `HeaderMissing`。エラーの文言に値・パスは入らない |
| PTX の検査 | 入口名の本文のある `.entry` があり、全関数の `matrix-mma` の命令が 1 件以上。読めない PTX は件数 0 と区別して失敗にする |
| 行の書式 | `kernel entry=<入口名> source_sha256=<64 桁> ptx_sha256=<64 桁> release=<版> options=<固定のオプションを , でつないだもの>`。探索先は出さない |

追加の試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `kernel_sources_declare_one_entry_each_and_include_the_wmma_headers` | 入口の宣言が 1 回、2 つのヘッダが独立の行、積和の呼び方、書き戻しの配置、オプション |
| `include_dir_value_must_be_a_unicode_absolute_path` | 無し・空・相対・非 UTF-8 の拒否と絶対パスの受理 |
| `include_dir_must_be_a_directory_with_mma_h` | `mma.h` の有無、ファイルや存在しないパスの拒否 |
| `compile_options_carry_the_fixed_options_and_one_include_path` | オプションと探索先の組み立て |
| `ptx_check_accepts_a_named_entry_with_a_matrix_mma_instruction` | `wmma.mma`・`mma.sync` の形、`.func` に置いた命令 |
| `ptx_check_rejects_a_wrong_entry_no_mma_or_unreadable_text` | 入口名違い、積和なし、コメントだけ、閉じない `{` |
| `kernel_line_carries_entry_hashes_release_and_options` | 行の欄、sha256 の桁と一致、版の取り出しと欠落の拒否 |

`device` module の `nvrtc_ptx_of_the_two_kernels_carries_the_entry_and_a_matrix_mma_instruction`（`#[ignore]`）は、2 つのカーネルを NVRTC で PTX にして検査し、`kernel` の行と `kernels total=2` を出す。NVRTC の失敗は固定の文言で、ログは出さない。

## 投入と出力の書き出し（3/5）

| 部品 | 振る舞い |
| ---- | -------- |
| 出力先 | 環境変数 `FANDHE_COOPMAT_OUTPUT_DIR`。空・無しは `Missing`、UTF-8 でなければ `NotUnicode`、絶対パスでなければ `NotAbsolute`、既存のディレクトリでなければ `NotADirectory`。エラーの文言に値・パスは入らない |
| ファイル名 | `<形>-<v1\|v2\|int>-<入口名>.f32`（例 `sq512-v1-coopmat_gemm_direct.f32`） |
| 書き出し | `create_new` で開く。既にあれば `AlreadyExists` で失敗し、上書きしない。名前が空、または `/`・`\`・`..` を含むときは `Io`。書いた後に `sync_all` |
| 詰めた後の寸法 | `[m', k', n']` はカーネルの定数 slot 3〜5 に渡す。A は m'×k'×2、B は k'×n'×2、C は m'×n'×4 バイト。積と `u32` への変換は checked |
| パイプライン | `Ptx` の入力で入口ごとに 1 つ。配置は slot 0〜2 が buffer（A・B・C）、slot 3〜5 が定数。v1・v2・int で使い回す |
| 投入 | `dispatch_ex` に起動の形を渡し、`submit`・`wait_blocking`・`poll` で完了を確かめてから C を `download_blocking` で読む。入口ごとに C を別に確保する |
| 出力 | 読んだ M'×N' 全体の f32 を little endian でファイルに書き、同じバイト列の `output` の行を出す。値は比べない |

流れ: 探索先と出力先の検査、2 つのカーネルの NVRTC と PTX の検査と `kernel` の行、device の取得、パイプライン 2 つ、v1・v2・int それぞれで `input` の 4 行、A・B の upload、入口ごとの投入・書き出し・`output` の行、確保したバッファの解放（成否に関わらず）。

形ごとの打ち切りの上限は、`sq512`・`odd37x41x53` が 120 秒、`sq2048` が 600 秒、`sq4096`・`rect4096x1024x4096` が 1800 秒。1 回の投入の完了待ちは 120 秒。

追加の試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `output_dir_value_must_be_a_unicode_absolute_path` | 無し・空・相対・非 UTF-8 の拒否と絶対パスの受理 |
| `output_dir_must_be_an_existing_directory` | ディレクトリの受理、ファイルや消した後のパスの拒否 |
| `output_file_name_joins_shape_kind_and_entry` | 名前の字句、30 個がすべて異なること |
| `write_new_file_creates_the_file_and_refuses_to_overwrite` | 内容の一致、2 回目の拒否と内容の不変、不正な名前・無いディレクトリの拒否 |
| `padded_dims_constants_and_bytes_follow_the_16_multiple_shape` | 詰めた後の寸法・定数・バイト数、形の番号の外の拒否 |

`device` module の `#[ignore = "requires a CUDA device"]` の試験は形ごとに 1 本で、`ptx_pipelines_write_the_outputs_of_sq512`・`..._sq2048`・`..._sq4096`・`..._rect4096x1024x4096`・`..._odd37x41x53`。

## 出力の比べ（4/5）

3/5 が書き出したファイルを `compare` module が読み、元の M×N だけを CPU の参照と比べて 1 行ずつ出す。

| 部品 | 振る舞い |
| ---- | -------- |
| 読む場所 | 環境変数 `FANDHE_COOPMAT_OUTPUT_DIR`（検査は 3/5 と同じ）の下の `<形>-<v1\|v2\|int>-<入口名>.f32` |
| 読み方 | 大きさを M'×N'×4 バイトと先に照らし、期待より多くは読まない。無い（`Missing`）・通常のファイルでない（`NotAFile`）・大きさ違い（`LengthMismatch`）・名前の拒否や読めない（`Io`）はどれも失敗で、`NG` にしない。エラーの文言に値・パスは入らない |
| 比べる範囲 | M'×N' の左上の M×N。詰め物の位置は比べない |
| 参照 | v1・v2 は `reference_gemm_sums` で、f32 の和・f64 の和・Σ\|a\|\|b\| を 1 回の走査で作る。v2 は v1 の参照の先頭 5 行を 3 本とも差し替えたもの。int は f32 の和。形ごとに v1 の参照は 1 回だけ作る |
| v1・v2 の判定 | `compare_sqrt_len_abs_sum`（[parity-tool](parity-tool.md)）。`\|f64(実測) − f64 の参照\| ≤ 8√K·2^-24 × Σ\|a\|\|b\|`。K は詰め物の前の長さ（`odd37x41x53` は 53）。有限でない値は位置と種類（NaN、同じ符号の無限大）の一致を求める |
| T1 の記録 | v1・v2 の行には、`compare_f32_with_special_values` と `T1` の件数とラベルも載せる。試験の合否には使わない |
| int の判定 | `compare_bits_f32`（f32 の参照との完全一致。零の符号は問わない） |
| ラベル | `OK` か `NG`。外れと有限でない値の食い違い（int は不一致の要素）がともに 0 なら `OK` |
| v1・v2 の行 | `compare shape=<形> kind=<v1\|v2> entry=<入口名> compared=<数> exceeded=<数> non_finite_mismatch=<数> t1_label=<OK\|NG> bound=sqrt_len_abs_sum bound_k=<K> bound_exceeded=<数> bound_non_finite_mismatch=<数> bound_max_ratio=<差 / 許容の最大> bound_max_at=<行,列\|none> bound_label=<OK\|NG> reference_sha256=<64 桁> output_sha256=<64 桁>`。`exceeded`・`non_finite_mismatch` は T1 の件数 |
| int の行 | `compare shape=<形> kind=int entry=<入口名> compared=<数> mismatched=<数> exact_label=<OK\|NG> reference_sha256=<64 桁> output_sha256=<64 桁>` |
| sha256 | `output_sha256` はファイルの全バイト（3/5 の `output` の行と同じ値）、`reference_sha256` は M×N の f32 の参照の little endian のバイト列 |

流れ: 形ごとに参照を作り、v1・v2・int × 2 入口（各 direct・chunked の順）の 6 行をすべて出してから、v1・v2 の `bound_label` か int の `exact_label` に `NG` が 1 つでもあれば失敗にする。

追加の試験（`compare::tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `compare_line_carries_counts_labels_and_the_two_sha256` | v1 と int の行の欄の並び、`OK`・`NG`、比の最大と位置、2 つの sha256 を計算し直した値との一致 |
| `read_output_rejects_a_missing_file_a_directory_and_a_wrong_length` | 無い・ディレクトリ・短い・長い・端数・不正な名前の拒否、長さの合う中身の一致 |
| `padded_output_matches_the_reference_and_one_element_off_is_ng` | 詰め物の値によらない `OK`、1 要素のずれと NaN の `NG`、端数・長さ違いの失敗 |
| `v2_float_reference_matches_a_full_recompute` | 差し替えた 3 本が全体の計算し直しとビットで一致 |
| `shape_compare_writes_six_rows_and_fails_on_a_missing_file` | 6 行の順と `OK`、1 要素のずれの `NG`、欠けたファイルの失敗 |
| `one_element_just_inside_the_bound_is_ok_and_just_outside_is_ng` | 許容の内側の端の f32 は `OK`、次の f32 は `NG`（K は詰め物の前の長さ） |
| `row_label_follows_the_bound_and_not_t1` | 行の合否が `bound_label` で決まること |
| `cpu_value_with_one_term_removed_is_ng` | CPU の値から 1 項だけ引いた要素の `NG` |
| `int_comparison_rejects_a_dropped_term_f16_accumulation_and_one_ulp` | 項の足し忘れ、1 項ごとの binary16 への丸め、最下位の 1 つのずれの不一致 |

`#[ignore = "reads output files; run with --release"]` の試験は形ごとに 1 本で、`written_outputs_of_sq512_match_the_reference`・`..._sq2048_...`・`..._sq4096_...`・`..._rect4096x1024x4096_...`・`..._odd37x41x53_...`。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_coopmat_device_tests
```

37 件が通り、`ignored` は 11 件。device の要る試験は `FANDHE_CUDA_INCLUDE_DIR` に `mma.h` のあるディレクトリの絶対パス、`FANDHE_COOPMAT_OUTPUT_DIR` に既存のディレクトリの絶対パスを設定し、フィルタを `cuda_coopmat_device_tests::device` にして `-- --ignored --nocapture --test-threads=1` を付けて流す（1 本ずつ直列に流し、出力の行を混ぜず、大きな形の資源の消費を重ねない）。

出力を読む比べの試験は、device も `FANDHE_CUDA_INCLUDE_DIR` も要らない。

```bash
cargo test --release -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_coopmat_device_tests::compare -- --ignored --nocapture --test-threads=1
```

`FANDHE_COOPMAT_OUTPUT_DIR` には、3/5 が書き出したファイルのあるディレクトリの絶対パスを設定する。
