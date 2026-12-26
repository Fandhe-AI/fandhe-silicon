# 下-2 の小さな行列積の列の型・入口・長さの拒否の所在（TASK-2171）

下-2（`crates/exec`）の `Exec::small_matmul_f32`・`Exec::small_matmul_f16` と、列の型・長さの検査の所在と動きをまとめる。
private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2171。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 列の型 | `crates/exec/src/operands.rs` の `SmallMatmulF32Operands`・`SmallMatmulF16Operands`（`lib.rs` から再公開） |
| 入口 | `crates/exec/src/entry.rs` の `Exec::small_matmul_f32`・`Exec::small_matmul_f16` |
| 操作の識別子 | `crates/exec/src/route.rs` の `OpId::SmallMatmulF32`・`OpId::SmallMatmulF16`（末尾の 2 値） |
| 理由の値 | 同じファイルの `UnavailableReason::NativeShapesUnknown` |
| 長さの検査 | `crates/exec/src/length.rs` の `check_matmul_lengths`（非公開。3 つの要素数を返す） |
| 経路の選び方 | `crates/exec/src/select.rs` の `select_route`（行列積の腕） |
| 計算 | `crates/exec/src/cpu.rs` の `small_matmul_f32`・`small_matmul_f16`（非公開。経路が `Cpu` の host の形） |
| 試験 | `length.rs` の `matmul_*`・`check_lengths_rejects_matmul_ops`、`select.rs` の `matmul_never_selects_native` |
| 公開面の検査 | `scripts/exec-surface-check.sh` の `OP_FNS`（11 件） |

## 列の型

a は m 行 k 列、b は k 行 n 列、c は m 行 n 列で、どれも行優先で隙間なく並べる。
f32 の型は a・b・c とも `f32`。f16 の型は a・b が binary16 のビット列（`u16`）、c が `f32`。
`Device` の形は feature `native-blocking-wait` の下だけに在る。

## 検査の順

入口は次の順に照らし、最初の 1 件を `Err(ContractError::InvalidArgument(..))` で返す。どれも能力を問い合わせず、c に書かない。

1. m・k・n のどれかが 0
2. m×k・k×n・m×n のどれかが `u64` であふれる
3. a・b・c のバイト数（a・b は f32 が 4、f16 が 2、c は 4）のどれかが `u64` であふれる
4. どれかのバイト数が device の `max_buffer_bytes` を超える（ちょうどは通る）
5. host の形で、a・b・c の長さが m×k・k×n・m×n と違う（`Device` の形は buffer の長さを照らさない）

## 返り値

検査を通った呼び出しは `query_ex` を 1 回呼ぶ。`memory()`・`queue()` は呼ばない。

| 場合 | 返り値 |
| ---- | ------ |
| 印がどちらも無い | `Ok(Outcome::Unavailable { report })`。`route` は `None`、`fallback_reason` は `OptInNotGiven` |
| 経路が `Cpu`・host の形 | `Ok(Outcome::Ran { report })`。c を計算して書く |
| 経路が `Cpu`・device の形（feature `native-blocking-wait`） | `Err(Unsupported { op: 入口の名前, .. })`。buffer に触れない |
| 経路が `GpuEmulated` | `Err(Unsupported { op: 入口の名前, .. })`。c に書かない |

段階が `S2`〜`S6` でも `Native` は候補に入らず、`native_reason` は `NativeShapesUnknown`。
能力の鍵は `FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX`。
`Exec::query_route` に行列積の 2 値を渡すと、`query_ex` を呼ばず `Err(InvalidArgument)` を返す。

## 事前の問い合わせ

`Exec::query_route_small_matmul(op, opt_in, m, k, n)` は、入口を呼ぶ前に経路の報告（`RouteReport`）を返す。
host の列は受けない。

検査の順は、`op` が行列積の 2 値か、続けて「検査の順」の 1〜4。どれかに当たれば `query_ex` を呼ばず `Err(InvalidArgument)` を返す。
通れば `query_ex` を 1 回呼び、`memory()`・`queue()` は呼ばない。

| 場合 | 返り値 |
| ---- | ------ |
| 印がどちらも無い | `Ok(report)`。入口の `Outcome::Unavailable` の `report` と等しい |
| 経路が決まった（f16） | `Ok(report)`。`route` は `Cpu` か `GpuEmulated`、`f32_denormal` は `None` |
| 経路が `Cpu`（f32） | `Ok(report)`。`f32_denormal` は `Preserve`・`Observed`。入口が `Ran` を返すときの `report` と等しい |
| 経路が `GpuEmulated`（f32） | `Err(Unsupported { op: "query_route_small_matmul", .. })` |

試験は `crates/exec/src/entry.rs` の `matmul_tests` にある。
`query_route_small_matmul_rejects_other_ops_without_query`・`query_route_small_matmul_rejects_bad_dims_without_query`・
`query_route_small_matmul_equals_entry_report_without_opt_in`・`query_route_small_matmul_f16_reports_selected_route`・
`query_route_small_matmul_f32_selected_route_is_unsupported`・`cpu_only_f32_report_is_preserve_and_matches_query`・
`f32_judgment_runs_once_and_f16_never`・`gpu_emulated_only_is_unsupported_and_c_untouched`。
公開面の検査の `OTHER_FNS` に `("Exec", "query_route_small_matmul")` を足してある。

## 長さの拒否の入口経由の試験

`crates/exec/tests/small_matmul_lengths.rs` は、公開のパスから 2 つの入口を呼び、拒否の動きを確かめる（feature は要らない）。
試験用の device（`common::Scripted`）の答えは `S2`・`Unsupported`・`S0` の 3 通りで、印は呼び出しごとの上書き 5 通りと既定 4 通りを組み合わせる。
どの拒否も、`InvalidArgument`・`query_ex()`・`memory()`・`queue()` の数えが 0・c が `SENTINEL_BYTE` のまま、を照らす。文言は照らさない。

| 試験 | 入力 | 照らすこと |
| ---- | ---- | ---------- |
| `zero_dimension_is_rejected` | m・k・n の空でない部分集合を 0 にした 7 組、`(0, u64::MAX, 1)` | 拒否される |
| `element_count_overflow_is_rejected` | `(2^32, 2^32, 1)`・`(1, 2^32, 2^32)`・`(2^32, 1, 2^32)`、上限 `u64::MAX` | 拒否される |
| `byte_length_overflow_is_rejected` | 上限 `u64::MAX`。要素数は収まり、バイト数があふれる組 | 拒否される |
| `over_max_buffer_bytes_is_rejected` | 上限 64。a だけ・b だけ・c だけが超える組 | 拒否される（列の長さは次元どおり） |
| `exact_limit_reaches_the_capability_query` | 上限 64 にちょうど収まる形。印がどちらも無い組 | `Ok(Outcome::Unavailable { .. })`・`query_ex()` が 1 回・c は番兵のまま |
| `host_length_mismatch_is_rejected` | `(2, 3, 4)` で a・b・c の 1 つを 1 短く／1 長く | 拒否される |

巨大な次元は数値として渡すだけで、列は小さい固定長にする。
このため `element_count_overflow_is_rejected`・`byte_length_overflow_is_rejected` は、あふれの検査を外しても host の長さの不一致で同じ拒否になる。あふれの検査そのものは `crates/exec/src/length.rs` の `matmul_checks_reject_each_case` が同じ形で照らす。
確かめるコマンドは `cargo test -p fandhe-silicon-exec --locked --test small_matmul_lengths`。

## 経路の報告の入口経由の試験

公開のパスから 2 つの入口と `Exec::query_route_small_matmul` を呼び、経路の報告と経路が決まった呼び出しの返しを確かめる（TASK-2171）。形は (2, 3, 4)。

| ファイル | feature | 内容 |
| -------- | ------- | ---- |
| `crates/exec/tests/small_matmul_routes.rs` | 要らない | host の形。試験用の device（`common::Scripted`）の答えと印の全組を呼ぶ |
| `crates/exec/tests/small_matmul_device.rs` | `native-blocking-wait` | device の形の buffer。確保・読み出しの数えと buffer の中身を前後で比べる |

`small_matmul_routes.rs` の試験:

| 試験 | 照らすこと |
| ---- | ---------- |
| `capability_key_is_the_only_input` | 行列積の鍵だけが `observed_level`・`native_reason` を決める |
| `no_opt_in_reports_unavailable` | 印が両方とも不許可なら `Ok(Unavailable)`。報告の 6 欄・c が番兵のまま・`memory()`・`queue()` の数えが 0 |
| `usable_level_never_selects_native` | `S2`〜`S6` でも経路は `Native` にならず、`native_reason` は `NativeShapesUnknown`。`Ran` は効く印が `Cpu` だけのときに限る |
| `route_without_compute_is_an_error` | 印が `GpuEmulated` を許すと `Err(Unsupported)`。`op` は入口の名前、c は番兵のまま |
| `query_matches_entry_report` | 入口の報告と事前の問い合わせの報告が等しい（`Ran` の報告の経路は `Cpu`）。`query_ex()` は 1 回 |
| `query_rejects_the_same_shapes` | 長さの拒否が事前の問い合わせにも当たり、`query_ex()` は 0 回 |
| `query_route_rejects_matmul_ops` | `query_route` は 2 値を `InvalidArgument` で拒み、ほかの操作は変わらない |

`small_matmul_device.rs` の試験は `device_form_rejects_shapes_without_touching_buffers`（拒否）と `device_form_reports_route_without_touching_buffers`（印なしは `Ok(Unavailable)`、印ありは `Err(Unsupported)`）で、どちらも buffer の中身が変わらない。

確かめるコマンド:

```text
cargo test -p fandhe-silicon-exec --locked --test small_matmul_routes
cargo test -p fandhe-silicon-exec --locked --features native-blocking-wait --test small_matmul_device
```

## CPU の経路

経路が `Cpu` に決まった host の形では、`crates/exec/src/cpu.rs` が std だけで c を計算する（TASK-2174）。

- 各要素は `+0.0` から始め、k の昇順に `f32::mul_add` で積む。c の元の値は読まない。f16 は a・b の要素を f32 に広げて同じ順で積み、f16 へ丸め戻さない
- k・n は `usize::try_from` で変換し、入らなければ列に触れる前に `InvalidArgument` を返す
- f32 の非正規化数の判定は、固定の入力 768 要素を 3 行 256 列の a、全部 1.0 の 256 行 1 列の b として同じ計算で流し、3 つの出力のビット列で決める。結果は `Exec` の値ごとに保持する。f16 は判定を持たない
- device の形は経路が `Cpu` に決まっても `Err(Unsupported)`。`GpuEmulated` も同じで、`Cpu` へ移さない

### CPU の経路の入口経由の試験

`crates/exec/tests/cpu_small_matmul.rs` は、公開のパスから 2 つの入口を host の形・印が `Cpu` だけで呼ぶ（TASK-2174。feature は要らない）。
device は `common::Scripted`、形は `fandhe_silicon_core::parity::small_matmul_inputs` の `SMALL_MATMUL_SHAPES` の 12 個、入力と参照は同じ `parity` の生成と参照の関数を使う。

| 試験 | 照らすこと |
| ---- | ---------- |
| `cpu_only_runs_without_submission` | 段階 8 値・印の渡し方 2 通りで `Ok(Ran)`・経路は `Cpu`。報告が事前の問い合わせと等しい。`query_ex()` は 1 回、`memory()`・`queue()` は 0 回 |
| `f32_exact_outputs_match_bits` | 整数の入力で、参照を f32 に丸めた値と `compare_bits_f32` で一致 |
| `f32_general_is_within_relative_bound` | 一様な入力で、`compare_relative_sum_f64_reference` の不一致が 0 |
| `f32_special_values_match` | NaN・無限大・零を含む入力で、同じ関数の不一致が 0 |
| `f32_subnormal_inputs_are_kept` | a に非正規化数を含む入力（b の非正規化数の要素は 1.0 に置き換える）で、同じ関数の不一致が 0。出力に非正規化数が 1 つ以上ある |
| `f16_outputs_are_within_relative_bound` | f16 の一様な入力と特別な値を含む入力で、同じ関数の不一致が 0 |
| `repeated_calls_are_bit_identical` | 同じ `Exec` の 2 回と別の `Exec` の 1 回で、出力のビット列と報告が等しい |

確かめるコマンドは `cargo test -p fandhe-silicon-exec --locked --test cpu_small_matmul`。

## 完了の条件の確かめ（6/6）

引く対象は `8445e52cb3898ea64cfb1b08bdc7fb2bf1db1db7`（5/6 の squash）。件数は、このコミットに対する `git grep` の出力の行数と、`cargo test` の出力の件数。試験は HEAD `17815cd6f39dbbaccb051dbe51903077d949c0df` で流した。

### 型・値・関数・試験の所在

型・関数は `git grep -nE '^ *pub (fn|struct|enum) <名前>\b' <コミット> -- <ファイル>`、列挙値は `git grep -nE '^ *<値の名前>\b' <コミット> -- <ファイル>`（`OpId::` などの接頭辞を除いた名前）を名前ごとに引いた。

| 種別 | ファイル | 名前 | 件数 |
| ---- | -------- | ---- | ---- |
| 型 2 | `crates/exec/src/operands.rs` | `SmallMatmulF32Operands`・`SmallMatmulF16Operands` | 各 1 |
| 値 3 | `crates/exec/src/route.rs` | `OpId::SmallMatmulF32`・`OpId::SmallMatmulF16`・`UnavailableReason::NativeShapesUnknown` | 各 1 |
| 関数 3 | `crates/exec/src/entry.rs` | `small_matmul_f32`・`small_matmul_f16`・`query_route_small_matmul` | 各 1 |

試験は `#[test]` の直後の `fn` の名前を引いた。名前の重なりは各ファイルで 0。

| ファイル | 引いた試験 | 件数 |
| -------- | ---------- | ---- |
| `crates/exec/src/entry.rs` | `invalid_dims_and_host_lengths_are_rejected_before_query`・`no_route_is_unavailable_with_one_query_and_c_untouched`・`selected_route_is_unsupported_and_c_untouched`・`query_route_rejects_small_matmul_without_query` の 4 本と `query_route_small_matmul_` で始まる 5 本 | 各 1 |
| `crates/exec/src/length.rs` | `matmul_checks_reject_each_case`・`matmul_limit_applies_to_each_column`・`matmul_exact_limit_returns_element_counts`・`check_lengths_rejects_matmul_ops` | 各 1 |
| `crates/exec/src/select.rs` | `matmul_never_selects_native` | 1 |
| `crates/exec/tests/small_matmul_lengths.rs` | `zero_dimension_is_rejected`・`element_count_overflow_is_rejected`・`byte_length_overflow_is_rejected`・`over_max_buffer_bytes_is_rejected`・`exact_limit_reaches_the_capability_query`・`host_length_mismatch_is_rejected` | 6 |
| `crates/exec/tests/small_matmul_routes.rs` | `capability_key_is_the_only_input`・`no_opt_in_reports_unavailable`・`usable_level_never_selects_native`・`route_without_compute_is_an_error`・`query_matches_entry_report`・`query_rejects_the_same_shapes`・`query_route_rejects_matmul_ops` | 7 |
| `crates/exec/tests/small_matmul_device.rs` | `device_form_rejects_shapes_without_touching_buffers`・`device_form_reports_route_without_touching_buffers` | 2 |

### 試験の件数

結果の行（`test result:`）を全部足した。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-exec --locked` | 166 | 0 | 0 |
| `cargo test -p fandhe-silicon-exec --locked --features native-blocking-wait` | 218 | 0 | 0 |
| `cargo test -p fandhe-silicon-exec --locked --features fault-injection` | 204 | 0 | 0 |
| `cargo test -p fandhe-silicon-exec --locked --test small_matmul_lengths` | 6 | 0 | 0 |
| `cargo test -p fandhe-silicon-exec --locked --test small_matmul_routes` | 7 | 0 | 0 |
| `cargo test -p fandhe-silicon-exec --locked --features native-blocking-wait --test small_matmul_device` | 2 | 0 | 0 |

feature を付けない構成の出力に `small_matmul_device` は 0 回。この試験のファイルは `required-features = ["native-blocking-wait"]` で、流れない。

### 公開の面の検査

`make exec-surface-check` の `record:` の行は `op_fns=11`・`op_fns_with_report=11`・`unlisted_fns=0`。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、`entry.rs`・`length.rs`・`select.rs` と上の 3 つの試験のファイルのどれも 0。

### 依存と unsafe の差

各段の squash そのもの（`<c>^..<c>`）の差で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/6 | `23583b8f` | 0 行 | 0 | 0 |
| 3/6 | `1e08dbe7` | 0 行 | 0 | 0 |
| 4/6 | `8239da70` | 0 行 | 0 | 0 |
| 5/6 | `8445e52c` | 0 行 | 0 | 0 |

`crates/exec/Cargo.toml` の差は 5/6 だけにあり、`[[test]]` の 1 項目（追加 4 行）。

### CI の run

| 項目 | 値 |
| ---- | -- |
| 5/6 の squash | `8445e52cb3898ea64cfb1b08bdc7fb2bf1db1db7` |
| 5/6 を祖先に持つ main の push の run | `50172323643` |
| run の head | `8445e52cb3898ea64cfb1b08bdc7fb2bf1db1db7` |
| 結論 | success |

## CPU の経路の完了の条件の確かめ

引く対象は `e48c6e619991bed820f7003efb6329b6d7d15b22`（2/4 の squash）と `00fc5f999af39a73ffb7f5c3b27c8f1adac02eee`（3/4 の squash）。
件数は、各コミットに対する `git grep` の出力の行数と、`cargo test` の出力の件数。試験は HEAD `539cdaa76e7862e8e5cacc4d6357baaa1d2319bd` で流した（TASK-2174）。

### 関数・試験の所在

関数は `git grep -nE '^ *(pub(\(crate\))? )?fn <名前>\b[<(]' <コミット> -- <ファイル>`、試験は `#[test]` の直後の `fn` の名前を名前ごとに引いた。

| コミット | ファイル | 名前 | 件数 |
| -------- | -------- | ---- | ---- |
| 2/4 | `crates/exec/src/cpu.rs` | 関数 `small_matmul_f32`・`small_matmul_f16`、試験 `small_matmul_hand_computed`・`small_matmul_accumulates_in_index_order` | 各 1 |
| 2/4 | `crates/exec/src/denormal.rs` | 試験 `small_matmul_input_is_denormal_and_f16_has_none` | 1 |
| 2/4 | `crates/exec/src/entry.rs` | 試験 `cpu_only_f32_report_is_preserve_and_matches_query`・`f32_judgment_runs_once_and_f16_never`・`gpu_emulated_only_is_unsupported_and_c_untouched` | 各 1 |
| 3/4 | `crates/exec/tests/cpu_small_matmul.rs` | 試験 `cpu_only_runs_without_submission`・`f32_exact_outputs_match_bits`・`f32_general_is_within_relative_bound`・`f32_special_values_match`・`f32_subnormal_inputs_are_kept`・`f16_outputs_are_within_relative_bound`・`repeated_calls_are_bit_identical` | 各 1 |

### 試験の件数

結果の行（`test result:`）を全部足した。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-exec --locked` | 178 | 0 | 0 |
| `cargo test -p fandhe-silicon-exec --locked --features native-blocking-wait` | 230 | 0 | 0 |
| `cargo test -p fandhe-silicon-exec --locked --features fault-injection` | 216 | 0 | 0 |
| `cargo test -p fandhe-silicon-exec --locked --test cpu_small_matmul` | 7 | 0 | 0 |
| `cargo test -p fandhe-silicon-exec --locked --test small_matmul_routes` | 7 | 0 | 0 |
| `cargo test -p fandhe-silicon-exec --locked --features native-blocking-wait --test small_matmul_device` | 2 | 0 | 0 |

### 公開の面の検査

`make exec-surface-check` の `record:` の行は `op_fns=11`・`op_fns_with_report=11`・`other_fns=6`・`unlisted_fns=0`・`shader_inputs=0`。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、`cpu.rs`・`denormal.rs`・`entry.rs` と `cpu_small_matmul.rs`・`small_matmul_routes.rs`・`small_matmul_device.rs` のどれも 0。

### 依存と unsafe の差

各段の squash そのもの（`<c>^..<c>`）の差で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/4 | `e48c6e61` | 0 行 | 0 | 0 |
| 3/4 | `00fc5f99` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 3/4 の squash | `00fc5f999af39a73ffb7f5c3b27c8f1adac02eee` |
| 3/4 を祖先に持つ main の push の run | `50493816186` |
| run の head | `97a4136f3771a10cb9928379a3be48e004433c14` |
| 結論 | success |

## 試験用の口で Native を外す指定（TASK-2173）

feature `fault-injection` の下の `Exec::force_unsupported` は、`OpId::SmallMatmulF32`・`OpId::SmallMatmulF16` も受ける。記録時点の表と既存の節は書き換えない。

| 点 | 今の値 |
| -- | ------ |
| 効き方 | 指定した型の入口と `query_route_small_matmul` だけ。型の 2 値は別々に指定する |
| 指定した型の報告 | `native_reason` は `ForcedUnsupported`。`observed_level` は `query_ex` の実際の値 |
| 2 つの型の指定 | 両方を指定すると、どちらの型も `Native` を外す。各型の報告は片方だけの指定と同じで、指定の順に依らない |
| 指定していない型・4 操作 | 変わらない。4 操作の指定も小さな行列積の報告を変えない |
| 経路 | `Native` を候補から外すだけで、`GpuEmulated`・`Cpu` の選び方は指定の無いときと同じ |
| 判定の差し込み | `Exec::inject_denormal` は小さな行列積の 2 値を今までどおり受けない |

確かめ方は `cargo test -p fandhe-silicon-exec --features fault-injection --test fault_injection_ports small_matmul`。
