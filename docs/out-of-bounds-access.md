# 範囲外のアクセスの保証の鍵と階の型（TASK-1586）の所在と本リポの現状

TASK-1586 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1586。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 鍵と階の型（2/6）

### 所在

- ファイル: `crates/core/src/out_of_bounds_access.rs`
- 公開のパス: `fandhe_silicon_core::out_of_bounds_access`（feature の条件なし）
- 鍵は `FeatureId` の `pub const` で 5 件。一覧は `OUT_OF_BOUNDS_ACCESS_KEYS`（長さ 5・下の表の順）
- 一覧は `FEATURE_QUERY_KEYS`（79 件）とは別で、重ならない

| 定数 | 文字列 |
| ---- | ------ |
| `OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED` | `cap:OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED` |
| `OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO` | `cap:OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO` |
| `OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO` | `cap:OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO` |
| `OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING` | `cap:OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING` |
| `OUT_OF_BOUNDS_ACCESS_PER_PIPELINE` | `cap:OUT_OF_BOUNDS_ACCESS_PER_PIPELINE` |

### 階の型

| 型 | 値（弱い順） |
| -- | ------------ |
| `BufferOutOfBoundsTier` | `Baseline`・`ZeroOrDiscard` |
| `ImageOutOfBoundsTier` | `Baseline`・`ZeroRead` |

- 2 つとも `non_exhaustive` で、`Ord` は宣言の順
- `is_at_least(self, floor)` は `self >= floor`
- バッファ側と画像側は別の型で、互いの比較・変換は無い
- `Baseline` より弱い値は無い

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib out_of_bounds_access
cargo test -p fandhe-silicon-core --doc -- out_of_bounds_access::
```

## 有効な階と要求の照らし（3/6）

### 型と関数

| 名前 | 内容 |
| ---- | ---- |
| `OutOfBoundsTiers` | バッファ側と画像側の階の組。組としての順序は無い。`BASELINE` は両方が規定 |
| `OutOfBoundsTierInputs` | `device_default`・`declared`・`pipeline_floor`・`stage_floor` の 4 つの入力（名前付きの欄） |
| `OutOfBoundsTierInputs::effective` | 軸ごとに 4 つの入力の最大を返す。弱める入力は無い |
| `OutOfBoundsTierInputs::requirements` | 要求の並び（`Vec<Requirement>`）を返す。`ComputeOps::create_pipeline_with_requirements` へそのまま渡せる |
| `OutOfBoundsTierInputs::check` | 並びを `Capabilities::query_ex` の値に照らす |
| `check_out_of_bounds_access_rules` | 5 鍵の値の規則の違反を全件返す（`OutOfBoundsAccessRuleViolation`） |

### 要求の並び

- 有効な階が、`device_default` と `declared` を合わせた階を超える軸だけ要求を積む（`required` は常に `S2`）
- 順は「バッファの階の鍵 → 画像の階の鍵 → パイプライン単位の鍵」。階の鍵を 1 件でも積んだときだけ、最後にパイプライン単位の鍵を 1 件積む
- 超える軸が無ければ空で、`check` は問合せずに `Ok(())` を返す

### 照らしの返す値

- 並びの順に引き、満たさない最初の 1 件で `ContractError::CapabilityInsufficient { feature, required, actual }`
- `actual` は引いた値そのまま（`S0` と `Unsupported` は区別される）

### 鍵の値の規則

- 値は `S0`・`S2`・`Unsupported` のどれか。それ以外は `UnexpectedLevel`
- バッファの 0 の鍵が `S2` で閉じ込めの鍵が `S2` でないとき `BufferZeroWithoutContained`

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib out_of_bounds_access
cargo test -p fandhe-silicon-core --doc -- out_of_bounds_access::
```

## 公開のパスからの試験（4/6）

### 所在

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/out_of_bounds_access_rules.rs` | 鍵の形・値の規則・有効な階・階の型。外の crate から公開のパスだけで引く。`test-support` が要る |

- 期待値は実装の関数から作らず、鍵の文字列と問合せの値をリテラルで書く
- 有効な階の期待は、4 つの入力に強い値があるかどうかから試験の中で求める

### 試験の入力と期待

| 試験 | 入力 → 期待 |
| ---- | ----------- |
| 鍵の形 | 5 鍵 → 文字列は 5 つで互いに異なり、接頭辞は共通。79 件の一覧には入らず、一覧の件数は 79 のまま |
| 値の返り | 各鍵に `S2`・`Unsupported`・`S0` を入れた表 → どの引き方でも入れた値のまま。ほかの鍵には漏れない |
| 行の無い鍵 | 1 鍵だけ行のある表 → 行のある鍵はその値、ほかの 4 鍵は一覧に無い鍵の値 |
| バッファの 0 の鍵 | 0 の鍵が `S2` で閉じ込めの鍵が `S0`・`Unsupported` → 違反 1 件。閉じ込めが `S2`、または 0 の鍵が `S2` でない → 違反なし |
| 有効な階 | 4 つの入力の 256 通り → 軸ごとの最大。どの入力よりも弱くならない |
| 弱めない | 宣言が何であっても、デバイスの既定と 2 つの下限が規定 → 有効な階は宣言のまま。要求は空 |
| 入力の欄 | 4 つの階の欄だけを持つ。欄が増えると分解の式がコンパイルできない |
| バッファ側の階 | 逆順を `sort` → `Baseline`、`ZeroOrDiscard` の順。外の crate の `match` に `_` が要る |
| 画像側の階 | 逆順を `sort` → `Baseline`、`ZeroRead` の順。外の crate の `match` に `_` が要る |

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support --test out_of_bounds_access_rules
```
