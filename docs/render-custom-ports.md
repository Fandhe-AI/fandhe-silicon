# 描画パイプラインと描画パスを利用者の具体型へ戻す行の能力の問合せ（TASK-867）

描画パイプラインと描画パスの `as_custom` に当たる 2 行を、能力の問合せの鍵と値として `crates/core` に置く。新しい関数・trait は足さない。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| 名前 | 役割 | 確かめ方 |
| ---- | ---- | -------- |
| `API_RENDER_PIPELINE_AS_CUSTOM`・`API_RENDER_PASS_AS_CUSTOM`・`CUSTOM_PORT_AVAILABLE`（`crates/core/src/capability.rs`） | 2 つの鍵と返す値 | 下の試験 |
| `check_render_custom_ports`（`crates/core/src/capability_rule.rs`。`test-support`） | 2 鍵の値の共通の検査 | 下の試験 |
| `StubCaps`・`StubDevice` の返し（`crates/core/src/stub_device.rs`。`test-support`） | 試験用の device が 2 鍵に値を返す | 下の試験 |
| `crates/core/tests/capability_render_custom_ports.rs` | device に触れない統合テスト | 下の「確かめ方」 |

## 能力の問合せの鍵と値（1/4）

| 鍵 | 文字列 | 値 |
| -- | ------ | -- |
| `API_RENDER_PIPELINE_AS_CUSTOM` | `api:wgpu/src/api/render_pipeline.rs:as_custom:34` | `CUSTOM_PORT_AVAILABLE`（段階 `S2`・理由なし・根拠 `RuntimeApi`） |
| `API_RENDER_PASS_AS_CUSTOM` | `api:wgpu/src/api/render_pass.rs:as_custom:410` | 同上 |

2 鍵は機能・downlevel・上限・形式の 4 つの鍵の一覧のどれにも入らない。

### 共通の検査

- `check_render_custom_ports(&D)`: `D: Capabilities + ?Sized`
- 照らす条件: 各鍵で `query` の段階が `S2`、`query_ex` の値が `CUSTOM_PORT_AVAILABLE` と等しい
- 違反: `CapabilityRuleViolation::CustomPortMismatch { feature, level, query }` を鍵ごとに全部集めて返す。表に行が無く `S0` を返す実装も違反になる

### 試験用の device

プロファイル・所有形態によらず 2 鍵に `CUSTOM_PORT_AVAILABLE` を返し、`check_render_custom_ports` を通す。既存の `check_custom_ports` の結果は変わらない。

### 試験と確かめ方

試験は、鍵の文字列と値、鍵の一覧との無関係、共通の規則 `check_query`・`check_query_ex`、試験用の device の全プロファイル・所有形態での `Ok`、行の欠落・`Unsupported`・理由違い・根拠違い・`query` と `query_ex` の食い違い・`query` だけの実装の拒否を確かめる。

```sh
cargo test -p fandhe-silicon-core --features test-support --test capability_render_custom_ports
```
