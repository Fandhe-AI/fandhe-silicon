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

## 要求の照らしと結果の保証の試験（5/6）

### 所在

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/out_of_bounds_access_check.rs` | 要求の照らし・要求を既存の操作へ渡す流れ・結果の保証の判定。外の crate から公開のパスだけで引く。`test-support` は要らない |

- 期待する鍵・階・値はリテラルで書き、実装の関数から作らない
- 結果の保証の判定（バッファの 0 か破棄・バッファの閉じ込め・画像の 0 の読み）は、試験のファイルの中の非公開の関数で、公開の型ではない

### 試験の入力と期待

| 試験 | 入力 → 期待 |
| ---- | ----------- |
| 満たす | 3 鍵が `S2` → バッファだけ・画像だけ・両方の下限のどれも `Ok` |
| 階の鍵が足りない | 階の鍵が `Unsupported`・`S0`・`S1` → `feature` は階の鍵、`required` は `S2`、`actual` は引いた値。`S0` と `Unsupported` は区別される |
| パイプライン単位の鍵だけが足りない | 階の鍵は `S2`、パイプライン単位の鍵が `Unsupported`・`S0` → `feature` はパイプライン単位の鍵 |
| 要求が無い | 下限が宣言か device の既定以下 → `requirements()` は空で、能力の無い device でも `check` は `Ok` |
| 不足の順 | 3 鍵とも不足 → バッファ、画像、パイプライン単位の順に最初の不足を返し、1 つずつ `S2` にすると次へ移る |
| パイプラインとステージ | 一方がバッファ、他方が画像の下限（逆も）→ 足りない側の鍵が `feature` |
| 既存の操作へ渡す | `requirements()` の出力を `create_pipeline_with_requirements` へ → 満たせば印が要求の列を持つ。足りなければ `check` と同じエラーで、印は作られない。空なら能力が無くても作れる |
| 既定の本体 | `create_pipeline` だけの型に空でない並び → `UnsupportedExtensionDefault` |
| 結果の保証 | バッファの 0 か破棄は `Zero`・`Discarded` だけ真。閉じ込めは範囲内だけ真で、桁あふれは偽。画像は RGB が 0 で A が 0 か 1 のときだけ真 |

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test out_of_bounds_access_check
```
