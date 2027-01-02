# 描画の比較の入力・正解の画像・記録の行（TASK-855）

描画の腕（実装）が同じ物を描き、CPU の正解の画像と比べて 1 フレーム 1 行を残すための共通の部品を、本リポのコードと公開テストから説明できる範囲で記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-855。ポインタのみ）。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 置き場 | `crates/core/src/parity/draw_gate_inputs.rs` |
| feature | `core` の `test-support` の裏。`graphics` は要らない |
| 依存 | 標準ライブラリだけ。`unsafe` を使わない。device に触れず、環境変数を読まない |
| 試験 | `crates/core/tests/parity_draw_gate_inputs.rs` |

## 行

- `DrawGateRow::ALL` は、描画の数（1000・10000・100000）、組の切り替え（`s0`・`s10`・`s1`）、動的な更新（`d0`・`d10`・`d100`）の順に入れ子で並ぶ。
- 名前は `n1000_s0_d0` の形。`DrawGateRow::from_name` は一覧の名前に一致する物だけを返す。

## 公開の口が返す値

表の「試験」は `parity_draw_gate_inputs` の中の関数名。

| 口 | 返す値 | 試験 |
| -- | ------ | ---- |
| `DRAW_GATE_WIDTH`・`DRAW_GATE_HEIGHT`・`DRAW_GATE_FRAME_COUNT` | 512・512・4。画像は `Rgba8Unorm` | `reference_image_paints_the_leading_pixels_only` |
| `draw_gate_vertex_bytes(mark)` | 48 バイト。頂点ごとに `f32` の x・y、`u32` の `mark`、0 の 4 バイト。x・y は画素を単位にした中心との差で、画素の位置への変換は描く側が行う | `vertex_bytes_hold_offsets_mark_and_padding` |
| `combo` | 0〜3 の番号。`s0` の行は常に 0、`s10` の行は 10 件ごとに、`s1` の行は 1 件ごとに 1 進み、4 で 0 に戻る | `state_changes_follow_the_draw_index` |
| `pipeline_index`・`vertex_buffer_index` | `combo` の下位ビットと上位ビット | 同上 |
| `is_dynamic` | `d100` の行は常に真、`d0` の行は常に偽、`d10` の行は番号が 10 で割り切れるとき真 | `dynamic_updates_follow_the_draw_index` |
| `dynamic_value` | `is_dynamic` が真なら `frame` の下位 1 バイト、偽なら 0 | 同上 |
| `draw_gate_color(index, combo, dyn)` | `[index の第 1 バイト, 第 2 バイト, 第 3 バイトの最下位ビット + (combo << 1) + ((dyn & 31) << 3), 128 + ((dyn >> 5) << 2)]` | `color_bytes_encode_index_combo_and_dynamic_value` |
| `DRAW_GATE_CLEAR_COLOR`・`DRAW_GATE_CLEAR_BYTES` | 消去の値の `f32` と 4 バイト。`draw_gate_color` の返しはこれと一致しない | `no_color_equals_the_clear_color` |
| `data_position` | 番号ごとのデータの置き場（8 バイト単位）。`is_dynamic` が真の番号を小さい順に詰め、続けて偽の番号を小さい順に詰めた並びでの位置。描画の数以上の番号は `None` | `data_positions_put_dynamic_draws_first` |
| `initial_data_bytes`・`frame_data_bytes` | `u32` 2 個の組の列。前者は全件で 2 個目が 0、後者は `is_dynamic` が真の件だけで 2 個目が `dynamic_value` | `data_bytes_match_the_positions` |
| `state_runs` | `combo` が変わらない番号の区間を先頭から並べた列 | `state_runs_are_maximal_and_contiguous` |

## 正解の画像と比べ

- `reference_image` は、全体を消去の色で埋め、行優先の添字 i の画素に描画 i の色を置く。
- `compare_draw_frame` は正解を中で作る。画像の長さが違えば、切り出す前にエラーで返る。
- 合否（`DrawGateComparison::is_match`）は、塗る画素が全部完全一致し、残りの画素が全部消去の色のときだけ真。
- 画像の全体を `T3` で比べた結果は `t3` で読める。合否には使わない。比べる関数は [pixel-parity-tool.md](pixel-parity-tool.md)。

## 検証の指定

`DrawGateValidation::from_values` は、`DRAW_GATE_VALIDATION_ENVS` の並びの値を受ける。呼ぶ側は `&DRAW_GATE_VALIDATION_ENVS.map(std::env::var_os)` を渡す。

| 値 | 結果 |
| -- | ---- |
| 全部 `1` | 検証あり（`v`） |
| 全部が未設定か `0` | 検証なし（`n`） |
| `1` と、`0` か未設定が混ざる | `Mixed` のエラー |
| 未設定・`0`・`1` 以外（空・UTF-8 でない値を含む） | `UnknownValue` のエラー |

## 記録の 1 行

`DrawGateRecord::new` は、腕・行・フレーム・検証の指定・描いた画像を受け、比べと SHA-256 の計算を中で行う。書き出しは `Display`（改行なし）で、次の順の欄を空白 1 つで区切る。

```text
draw-gate: arm=<腕> row=<行> frame=<番号> validation=<v|n> sha256=<64 桁> drawn_matched=<数> stray=<数> near=<数> max_diff=<数>
```

- 腕の綴りは `DrawGateArm::ALL` の `name`。行の途中から拾うときは `DRAW_GATE_RECORD_PREFIX` を探し、そこから行末までを読む。
- 読み取り（`FromStr`）は、印から始まる 1 行だけを受ける。欄の欠け・重なり・未知・順の違い・余り、小文字でない SHA-256、先頭の 0 や符号、欄の型に収まらない数（`max_diff=256` など）は `Format` のエラー。
- フレーム番号、`drawn_matched`（描画の数以下）、`stray`（残りの画素数以下）、`near`（全画素数以下）が上限を超えれば `Range` のエラー。
- エラーは入力の文字列を持たない。

## 確かめ方

```bash
cargo test --locked -p fandhe-silicon-core --features test-support --test parity_draw_gate_inputs
```

## Metal の描画の口で描く試験

契約の crate の `crates/contract/src/metal_draw_gate_device_tests.rs` は、`create_render_pipeline` と `draw_ex` で行を描き、読み戻した画像を正解と比べる（TASK-855。腕の名前は `B`）。
`tests/` のビルドでは描画の投入が `Unsupported` になるので、`src/` の単体試験に置く。

- 1 フレームを 1 つの描画パスで描く。描画ごとに、パイプライン（2 つ）・頂点バッファ（2 つ）・slot 1 の定数 `[i, dyn]` を渡す。
- 完了の待ち（`wait_blocking`）に期限を付けない。
- 出力は、先に改行を 1 つ、続けて 1 フレームに 1 行の記録。正解と違うフレームも行を出し、全部の行を描いた後に試験が失敗する。
- 検証の指定が決まらなければ（`Mixed`・`UnknownValue`）、device を開く前に失敗する。

| 試験（`metal_draw_gate_device_tests::device::` の中） | 受け持つ行 |
| ---- | ---------- |
| `thousand_draw_rows_match_the_reference` | 描画の数が 1000 の行 |
| `ten_thousand_draw_rows_match_the_reference` | 描画の数が 10000 の行 |
| `hundred_thousand_draw_rows_match_the_reference` | 描画の数が 100000 の行 |

3 本は macOS で `native-blocking-wait` を有効にしたときだけビルドされ、`#[ignore]` 付き。1 本ずつ名前を指定して流す。

```bash
cargo test --locked -p fandhe-silicon-contract --features backend-metal,graphics,test-support,native-blocking-wait --lib metal_draw_gate_device_tests::device::<試験の名前> -- --exact --ignored --nocapture --test-threads=1
```

添字と定数の選び方、行の割り当て、出力は、同じファイルの `metal_draw_gate_device_tests::parts` が device なしで確かめる。

```bash
cargo test --locked -p fandhe-silicon-contract --features backend-metal,graphics,test-support --lib metal_draw_gate_device_tests::parts
```

## wgpu で描く腕

比較基準の別 workspace の `baseline-wgpu/crates/gemm-arm` が、同じ行を wgpu で描く（TASK-855。腕の名前は `W1`・`W2`・`W3`）。

| 項目 | 置き場 |
| ---- | ------ |
| 描画の経路と描画の並び | `src/draw_gate.rs` |
| シェーダー | `src/shaders/draw_gate.wgsl`（検査ありの `create_shader_module` で作る） |
| コマンド | `src/bin/draw-gate-wgpu.rs` |
| 試験 | `tests/draw_gate.rs` |

- どの腕も、1 フレームを 1 つの描画パスで描く。組が同じ描画の区間の頭でパイプラインと頂点バッファを設定し、描画ごとの `[i, dyn]` は読むだけの storage buffer を開始の instance（`data_position`）で引く。
- `W1` は描画ごとに `draw` を呼ぶ。`W2` は同じ列を行の頭で render bundle に 1 回記録し、毎フレーム実行する。`W3` は区間ごとに `multi_draw_indirect` を呼ぶ。
- 背後実装は macOS では Metal、ほかの OS では Vulkan で、環境変数による上書きは読まない。Metal 以外で流した結果は、Metal の描画の確かめにならない。
- 検証の指定が `v` なら instance の旗は `InstanceFlags::debugging()`、`n` なら `InstanceFlags::empty()`。
- どの腕も、頂点の段の storage（`VERTEX_STORAGE`）と `BASE_VERTEX` が要る。`W3` はさらに `INDIRECT_EXECUTION` と `INDIRECT_FIRST_INSTANCE` が要る。足りなければ、device を要求する前に失敗する。
- 完了の待ちに期限を付けない。
- wgpu のエラーなどの実行の失敗が 1 件でもあれば、記録の行を 1 行も出さない（途中の行で起きても、前の行の分も出さない）。
- 終了コードは、全部のフレームが正解と一致すれば 0、全部の行を出して不一致があれば 1、使い方・検証の指定・実行の失敗は 2。引数と検証の指定は、device に触れる前に確かめる。

```bash
cargo run --locked --manifest-path baseline-wgpu/Cargo.toml -p baseline-wgpu-gemm-arm --bin draw-gate-wgpu -- <W1|W2|W3>
cargo test --locked --manifest-path baseline-wgpu/Cargo.toml -p baseline-wgpu-gemm-arm --test draw_gate
```

device の要る試験（`every_arm_matches_the_reference_on_one_row`。1 行を 3 つの腕で描く）は `#[ignore]` 付き。ほかの試験は device を使わない。

## 記録の行を集めて合否を出す道具

`measure/crates/draw-gate/`（package `measure-draw-gate`、bin `draw-gate`）は、腕の出力を集めて合否を出す（TASK-855）。
依存は path の `fandhe-silicon-core`（`test-support`）だけで、`unsafe` を使わず、device に触れない。

```bash
cargo run --locked --manifest-path measure/Cargo.toml -p measure-draw-gate -- <ログ>...
cargo test --locked --manifest-path measure/Cargo.toml -p measure-draw-gate
```

### 集め方とそろい

- 引数はログのパスの並び（1 つ以上）。オプションは無い。1 つのログは `MAX_LOG_BYTES`（16 MiB）まで。
- 行の中のどこかに `DRAW_GATE_RECORD_PREFIX` があれば、そこから行末までを 1 つの記録として読む。読めなければ失敗する。印の無い行は無視する。
- 腕（`DrawGateArm::ALL`）× 行（`DrawGateRow::ALL`）× フレーム × 検証の指定（`v`・`n`）の全部が 1 回ずつ要る。抜けと重なりは失敗で、中身が同じ 2 行も重なりになる。
- そろってから、道具が正解の画像の SHA-256 を自分で計算する。

### 合否

腕 × 行が 1 組。組の中の全部のフレームと検証の指定を通して次の 4 点を別々に見て、1 つでも落ちた組は不合格になる。

| 点の名前 | 通る条件 |
| -------- | -------- |
| `validation` | 同じ腕・行・フレームの `v` と `n` の SHA-256 が同じ |
| `arm-b` | 同じ行・フレーム・検証の指定の腕 `B` と SHA-256 が同じ |
| `t3` | 記録の `near` の割合と `max_diff` が `T3` を満たす |
| `drawn` | `drawn_matched` が描画の数と同じで、`stray` が 0 で、SHA-256 が正解と同じ |

SHA-256 と件数が食い違う行（片方だけが正解を示す行）は、読み取りの失敗にはせず、`drawn` が落ちる。

### 出力と終了コード

組ごとの 1 行と、最後のまとめの 1 行を標準出力に出す。`failed` は落ちた点の名前を `,` で区切り、無ければ `-`。
`must_stop` は、腕 `B`・`W1`・`W2`・`W3` のどれかに不合格の組があれば `true`。

```text
draw-gate-judge: arm=<腕> row=<行> result=<pass|fail> failed=<名前|->
draw-gate-judge: groups=<数> passed=<数> must_stop=<true|false>
```

| 終了コード | 場合 |
| ---------- | ---- |
| 0 | 全部の組が合格 |
| 1 | そろっていて、不合格の組がある |
| 2 | 引数が無い、読めない、大きすぎる、読めない行、重なり、抜け、正解を作れない、出力の失敗 |

終了コードが 2 のときは、書き出しの途中の失敗を除いて、標準出力に何も出さない。
標準エラーは英語の 1 行で、入力の文字列とパスを含まない。

## Metal を直に呼んで描く腕

測定専用の別 workspace の `measure/crates/metal-gemm-arm` が、同じ行を Metal の直の呼び出しで描く（TASK-855。腕の名前は `D-plain`・`D-ind`・`D-icb`）。

| 項目 | 置き場 |
| ---- | ------ |
| 固定の MSL・描画の並び・範囲の照らし（device に触れない） | `src/draw_gate.rs` |
| 1 行を描く入口 `run_draw_gate_row`（macOS 向け。safe な関数で、ソースを引数で受けない） | `src/metal.rs` |
| コマンド | `src/bin/draw-gate-metal.rs` |
| 試験（device を使わず、どの OS でも流れる） | `tests/draw_gate.rs` |

- どの腕も、1 フレームを 1 つの描画パスで描く。`D-plain`・`D-ind` は、パイプラインと頂点バッファを、組が変わる描画の前でだけ設定する。
- `D-plain` は描画ごとに `[i, dyn]` を定数として渡して描く。`D-ind` は全件のデータのバッファを開始の instance（`data_position`）で引き、描画ごとに間接描画を呼ぶ。
- `D-icb` は、行の頭で間接コマンドバッファに描画の数の命令を 1 回だけ記録し、毎フレーム全部を実行する。命令はパイプライン（間接コマンドバッファに対応させて作る物）と頂点の段の 2 つのバッファを自分で持つ。実行の前に、使うバッファを encoder に知らせる。フレームごとに変わるのは、データのバッファの中身だけ。
- `D-icb` は組が変わらなくても、命令ごとにパイプラインと頂点バッファを記録する。頂点の入口とデータの引き方は `D-ind` と同じ。
- `D-icb` の実行の命令は、1 つで指定する命令の数が 16384 以下になるように分け、順に積む。描画の数が 100000 の行では 1 フレームに 7 個、1000 と 10000 の行では 1 個になる。
- `D-icb` は、device が Apple3 か Mac2 の族でなければ、投入せずに失敗する。
- フレームの完了を待って状態を確かめてから画像を読み、その後で次のフレームのデータを書く。完了の待ちに期限を付けない。
- 頂点・データ・間接描画の引数・間接コマンドバッファの命令の件数と範囲・画像の写しの範囲は、投入の前に照らし、外れたら投入しない。
- 全部の行を描き終えてから、記録の行をまとめて標準出力に出す。実行の失敗が 1 件でもあれば、記録の行を 1 行も出さない。
- 終了コードは、全部のフレームが正解と一致すれば 0、全部の行を出して不一致があれば 1、使い方・検証の指定・実行の失敗と macOS の外は 2。引数と検証の指定は、device に触れる前に確かめる。

```bash
cargo run --locked --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --bin draw-gate-metal -- <D-plain|D-ind|D-icb>
cargo test --locked --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --test draw_gate
cargo test --locked --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --test draw_gate_macos -- --ignored --test-threads=1
```

device の要る試験（`tests/draw_gate_macos.rs` の `every_arm_matches_the_reference_on_one_row`。1 行を 3 つの腕で描く）は、macOS だけでビルドされ、`#[ignore]` 付き。
