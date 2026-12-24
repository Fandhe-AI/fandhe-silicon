# 能力の拡張の鍵（TASK-2496）の所在と一覧

TASK-2496 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2496。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

- ファイル: `crates/core/src/capability_extension_key.rs`
- 公開のパス: `fandhe_silicon_core::capability_extension_key`（feature の条件なし）
- 鍵は静的な定数（`FeatureId`）で、能力問合せの口へ渡して使う。鍵があることは、その機能を使えることを意味しない

## 一覧

| 名前 | 長さ | 中身 |
| ---- | ---- | ---- |
| `SUBGROUP_SET_KEYS` | 7 | subgroup 演算の集合の鍵（`feature:SUBGROUP.` で始まる） |
| `CAPABILITY_EXTENSION_KEYS` | 94 | `cap:` で始まる鍵。`texture_extension_key`・`out_of_bounds_access` の既存の定数も同じ値のまま並ぶ |
| `CAPABILITY_ENTRY_KEYS` | 14 | `CAPABILITY_EXTENSION_KEYS` の部分列（順は同じ） |

既存の `FEATURE_QUERY_KEYS` とは重ならない。

## 確かめ方

```text
cargo test -p fandhe-silicon-core --lib capability_extension_key
cargo test -p fandhe-silicon-core --doc -- capability_extension_key::
```

## 表を返す問合せの型

- ファイル: `crates/core/src/capability_entries.rs`
- 公開のパス: `fandhe_silicon_core::capability_entries`（feature の条件なし）
- 型: `CapabilityEntries`（鍵の単位の値と要素ごとの値の列）・`CapabilityEntry`・`CapabilityElement`・`MatrixOperation`・`NumericType`・`NumericUsage`・`MatrixExtensionWork`、定数 `MAX_CAPABILITY_ENTRIES`
- 組み立ては `CapabilityEntries::new` と `capture_failed` だけ。欄は非公開で、規則に外れる入力は `InvalidArgument` で拒まれる
- 一覧に無い要素の値は `UNLISTED_FEATURE_QUERY`。鍵の単位の値は個々の要素が使えることを表さない

```text
cargo test -p fandhe-silicon-core --lib capability_entries
cargo test -p fandhe-silicon-core --doc -- capability_entries::
```

## 表を返す問合せの操作と検査の関数

- 操作: `Capabilities::query_entries(key)`。既定の実装は `query_ex(key)` を 1 回だけ呼び、その値を鍵の単位にした、要素の空の表を返す。規則に外れる値は鍵の単位が `S0` の表になる
- 包む型（`ScopedDevice`・`CallProbe`）は内側の値をそのまま返す。`StrictFeatureGate` は絞られる鍵で、内側を呼ばずに要素の空の表を返す。`FaultInjecting` は能力の取得の失敗と、対象の鍵への差し替えの筋書きで、内側を呼ばずに表を返す
- 検査の関数: `fandhe_silicon_core::capability_extension_check`（`test-support` の裏）の `check_rowless_capability_keys` と `RowlessCapabilityKey`。行の無い鍵が、`query`・`query_ex`・`query_entries` のすべてで行の無い値を返すことを確かめ、外れた鍵を渡された順に返す

```text
cargo test -p fandhe-silicon-core --features test-support,fault-injection --lib -- capability_extension_check strict_gate fault::decorator
cargo test -p fandhe-silicon-core --features test-support --doc -- capability:: capability_extension_check::
```

## 鍵の一覧と行の無い鍵の公開テスト

- ファイル: `crates/core/tests/capability_extension_keys.rs`（feature `test-support` が要る）
- 3 つの一覧（7・94・14）の文字列が、リテラルと順も含めて一致する。表の鍵の一覧は拡張の鍵の一覧の部分列
- 既存の module の定数 15 が、拡張の鍵の一覧に 1 回ずつ並ぶ
- 行の無い表と試験用の device（15 組）で、2 つの一覧の全鍵が行の無い鍵の検査を通る。理由の違う値は、渡された順にすべて返り、1 鍵だけ外れた表ではその 1 鍵だけが返る

```text
cargo test -p fandhe-silicon-core --features test-support --test capability_extension_keys
```

## 表の組み立ての規則の公開テスト

- ファイル: `crates/core/tests/capability_entries_rules.rs`（feature は要らない）
- 鍵の単位と要素の値を、段階・理由・根拠の 32 組で回し、通る組が鍵の単位で 11、要素で 10 になる。拒まれるときの文言の頭も確かめる
- `S0`・`Unsupported` の鍵は要素を持てない。同じ要素の重なりは 3 種の要素のどれでも拒まれ、用途や大きさだけ違う要素は別の要素になる
- 要素の数は 1024 個まで通り、1025 個で拒まれる。規則を複数同時に破ると、件数・鍵の値・鍵の段階・要素の順の最初の 1 件で拒まれる
- `element` は渡した値を返し、入れていない要素や欄が 1 つ違う行列の組では `UNLISTED_FEATURE_QUERY` を返す

```text
cargo test -p fandhe-silicon-core --test capability_entries_rules
```

## 表を返す問合せの公開テスト

- ファイル: `crates/core/tests/capability_query_entries.rs`（feature `test-support` と `fault-injection` が要る）
- `query_entries` を上書きしない device（段階を回した表と 15 組の試験用 device）は、全鍵で鍵の単位が `query_ex` の値と等しく、要素が空の表を返す
- 上書きした実装は、`&dyn Capabilities` 越しでも鍵の単位・要素の中身と順がそのまま返る
- `StrictFeatureGate` は、旗があるとき表の鍵 14 個を含む絞られる鍵で内側を呼ばずに `Unsupported`・要素なしの表を返し、旗が無いときは内側の値が返る
- `FaultInjecting` は、取得の失敗で `S0`、対象の鍵への差し替えと能力不足でそれぞれの `query_ex` の値の鍵の単位と空の要素を、内側を呼ばずに返す。対象でない鍵は内側の値が返る。規則に外れる差し替えの値は、`S0` で要素なしの表になる
- 要素の値は鍵の単位の値に引かれず、入れていない要素は `UNLISTED_FEATURE_QUERY` が返る。包む型越しでも同じ

```text
cargo test -p fandhe-silicon-core --features test-support,fault-injection --test capability_query_entries
```

## 完了の条件の確かめ（8/8）

引く対象は `ecd56938`（7/8 の squash）。件数は、このコミットに対する `git grep` の出力の行数と、`cargo test` の出力の件数。試験は HEAD `733c0b9a3b057ba071792b1b75bbca86ecc5e931` で流した。

### 型・関数・試験の所在

名前の定義の形（`^pub const <名前>:`・`^pub (enum|struct) <名前>\b`・`fn <名前>`）で名前ごとに引いた。

| ファイル | 名前 | 件数 |
| -------- | ---- | ---- |
| `crates/core/src/capability_extension_key.rs` | `SUBGROUP_SET_KEYS`・`CAPABILITY_EXTENSION_KEYS`・`CAPABILITY_ENTRY_KEYS` | 各 1 |
| `crates/core/src/capability_entries.rs` | `NumericType`・`NumericUsage`・`MatrixExtensionWork`・`MatrixOperation`・`CapabilityElement`・`CapabilityEntry`・`CapabilityEntries`・`MAX_CAPABILITY_ENTRIES`・`capture_failed`・`key_query`・`entries`・`element` | 各 1 |
| 同上 | `new`（`MatrixOperation` と `CapabilityEntries`） | 2 |
| `crates/core/src/capability.rs` | `query_entries` | 1 |
| `crates/core/src/capability_extension_check.rs` | `check_rowless_capability_keys`・`RowlessCapabilityKey` | 各 1 |
| `crates/core/src/` の包む型の転送（`scoped_device.rs`・`strict_gate.rs`・`fault/decorator.rs`。試験用のモックは数えない） | `fn query_entries(` | 各 1 |
| `crates/contract/src/dispatch_call_probe.rs` | `fn query_entries(` | 1 |

試験は `#[test]` の数。

| ファイル | 段 | 件数 |
| -------- | -- | ---- |
| `crates/core/src/capability_extension_key.rs` | 2/8 | 4 |
| `crates/core/src/capability_entries.rs` | 3/8 | 9 |
| `crates/core/src/capability_extension_check.rs`・`strict_gate.rs`・`fault/decorator.rs` | 4/8 | 4（`default_query_entries_calls_query_ex_once_and_fails_closed`・`only_query_entries_mismatch_is_reported`・`query_entries_is_gated_without_calling_inner`・`query_entries_follows_script`） |
| `crates/core/tests/capability_extension_keys.rs` | 5/8 | 6 |
| `crates/core/tests/capability_entries_rules.rs` | 6/8 | 8 |
| `crates/core/tests/capability_query_entries.rs` | 7/8 | 6 |

### 一覧の長さ

`SUBGROUP_SET_KEYS` 7・`CAPABILITY_EXTENSION_KEYS` 93・`CAPABILITY_ENTRY_KEYS` 14。`capability_extension_keys` の試験が、3 つの長さと中身を確かめる。

### 試験の件数

結果の行（`test result:`）の件数。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --locked --features test-support,fault-injection --test capability_extension_keys` | 6 | 0 | 0 |
| 同 `--test capability_entries_rules` | 8 | 0 | 0 |
| 同 `--test capability_query_entries` | 6 | 0 | 0 |
| 同 `--lib -- capability_extension_key capability_entries capability_extension_check strict_gate fault::decorator` | 26 | 0 | 0 |

`--lib` は名前の部分一致で絞るので、これらの module の外の試験も入る。

### 公開面の検査

`make public-api-check` の結果は `ok: 10 public API document(s) checked, no wgpu-family references`。走査したアイテムは 26,538 件、wgpu 系の型への参照は 0 件。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、`crates/core` で 2/8 の前（`3be9b499^`）と `ecd56938` のどちらも 1 件（`crates/core/tests/parity_gemm_inputs.rs`）。新しい 3 つの試験ファイルの中は 0。

### 依存と unsafe の差

各段の squash そのもの（`<c>^..<c>`）の差で測った。

| 段 | squash | 依存の表・`Cargo.lock`・`deps-approved.toml` の差 | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/8 | `3be9b499` | 0 行 | 0 | 0 |
| 3/8 | `b4cb0d40` | 0 行 | 0 | 0 |
| 4/8 | `b761c9f2` | 0 行 | 0 | 0 |
| 5/8 | `63d3da94` | 0 行 | 0 | 0 |
| 6/8 | `bcb4fd78` | 0 行 | 0 | 0 |
| 7/8 | `ecd56938` | 0 行 | 0 | 0 |

5/8 と 7/8 は `crates/core/Cargo.toml` に 4 行ずつ足す。中身は `[[test]]` の項目（`name`・`required-features`）だけで、依存の表は変えない。

### CI の run

| 項目 | 値 |
| ---- | -- |
| 7/8 の squash | `ecd56938` |
| 7/8 を祖先に持つ main の push の run | `50207337933` |
| run の head | `9b9a344a646b617eeae61381109841c1f51be7c0` |
| 結論 | success |
