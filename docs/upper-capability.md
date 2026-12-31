# 上の層の能力・上限・情報の問合せ（TASK-2390）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2390。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| device の型 | `UpperDevice<'d>`（`crates/upper/src/device.rs`） |
| adapter の型 | `UpperAdapter<'a>`（`crates/upper/src/adapter.rs`）。持つのは `&'a dyn Adapter` だけ |
| 公開のパス | `fandhe_silicon_upper::UpperDevice`・`fandhe_silicon_upper::UpperAdapter`（feature の条件なし） |
| doctest | `UpperDevice::query` と `UpperAdapter` の rustdoc の例 |
| 統合テスト | `crates/upper/tests/upper_capability.rs`・`crates/upper/tests/upper_adapter_info.rs` |

答えの型は `fandhe-silicon-core` にある。

## 関数ごとの動き

| 関数 | 呼ぶ下の層の操作（1 回） | `UpperDevice` | `UpperAdapter` | 答えの型（値のまま） |
| ---- | ---- | ---- | ---- | ---- |
| `query` | `Capabilities::query` | あり | あり | `CapabilityLevel` |
| `query_ex` | `Capabilities::query_ex` | あり | あり | `CapabilityQuery`（段階・理由・根拠） |
| `query_list` | `Capabilities::query_list` | あり | あり | 鍵と `CapabilityQuery` の組の列 |
| `texture_format_features` | `Capabilities::texture_format_features` | あり | あり | `TextureFormatFeatures` |
| `limits` | `Capabilities::limits` | あり | あり | `&LimitsTable`。借用は、包んだ値が生きる間使える |
| `query_value` | `Capabilities::query_value` | あり | あり | `LimitValueQuery` |
| `diagnostics` | `Device::diagnostics` | あり | なし | `DeviceDiagnostics` |
| `backend` | `Device::backend` | あり | なし | `BackendKind` |
| `info` | `Adapter::info` | なし | あり | `&AdapterInfo`。借用は、包んだ adapter が生きる間使える |

- `UpperAdapter::new` は契約の操作を呼ばない。`Box<dyn Adapter>`・`Box<dyn SyncAdapter>` は `&*boxed` で渡す。
- 取得の失敗（`S0`）と、使えないこと（`Unsupported`）は、別の値のまま返る。
- 上限の表を持つ下の層でも、`query_value` の答えは下の層の `query_value` の値だけで決まる。
- `info` が返すのは下の層と同じ参照で、`InfoValue::Unavailable`・`InfoValue::ReadFailed` の欄もそのまま見える。
- `diagnostics` の名前は、空でも前後に空白があってもそのまま返る。

## 試験

`upper_capability.rs` の能力と上限の試験は、同じ照らしを `UpperDevice` と `UpperAdapter` の両方に当てる。

| 試験（`upper_capability.rs`） | 照らすこと |
| ---- | ---- |
| `each_query_calls_the_same_operation_once_and_returns_its_value` | 6 つの問合せそれぞれの、下の層の呼び出しの記録・引数・答え。下の層は操作ごとに別の値を返す |
| `query_and_query_ex_keep_every_level` | 段階の全部の値 |
| `query_list_passes_every_list` | `KeyList` の全部の値 |
| `texture_format_features_passes_every_format` | `TextureFormat::all()` の全部の形式 |
| `same_table_gives_the_same_answers_for_every_backend_and_name` | 背後実装の種類・adapter の名前・ベンダーの番号を変えても、同じ表なら同じ答え。`backend`・`diagnostics`・`info` は呼ばれない |
| `capture_failure_stays_s0_in_every_query` | 取得の失敗が `S0` のまま |
| `insufficient_capability_stays_unsupported_in_every_query` | 使えない鍵だけが `Unsupported` のまま |
| `every_reason_and_evidence_stays_as_is` | 理由の全部の値と、根拠の全部の値と根拠なしの組 |
| `limits_keep_every_value_and_the_same_reference` | 上限の 3 項目の値と、下の層と同じ参照 |
| `limits_borrow_outlives_the_wrapper` | 包んだ値を捨てた後も上限の借用が使える |
| `query_value_keeps_every_kind_of_answer` | 値あり（`LimitValue` の全部の種類）・`S0`・`Unsupported`・`UNLISTED_LIMIT_VALUE_QUERY` |
| `query_value_passes_every_key_and_is_not_filled_from_the_limits` | `LIMIT_VALUE_KEYS`・`XLIMIT_VALUE_KEYS` の全部の鍵。上限の表を持つ下の層でも答えは `UNLISTED_LIMIT_VALUE_QUERY` |
| `diagnostics_calls_the_device_once_and_returns_both_fields` | 2 欄 |
| `diagnostics_are_not_trimmed_filled_or_matched_to_the_backend` | 空・空白つき・`backend` と合わない名前もそのまま |
| `backend_calls_the_device_once_and_returns_every_kind` | 背後実装の種類の全部の値 |

| 試験（`upper_adapter_info.rs`） | 照らすこと |
| ---- | ---- |
| `info_calls_the_adapter_once_and_returns_the_same_reference` | `info` が 1 回呼ばれ、下の層と同じ参照が返る |
| `info_keeps_the_fields_without_a_source_unavailable` | `AdapterInfo::new` のままの 9 欄が `Unavailable(NoSource)` のまま |
| `info_keeps_known_values_as_is` | 値のある欄（空の文字列・0・`false` も） |
| `info_keeps_the_reason_a_value_is_missing` | `Unavailable(NotExposed)`・`ReadFailed` の欄 |
| `boxed_adapter_can_be_wrapped` | `Box<dyn Adapter>` を包める |
| `sync_adapter_can_be_wrapped` | feature `sync-request` のビルドで `Box<dyn SyncAdapter>` を包める |

## 背後実装や製品の名前での分岐の走査

`crates/upper/src` の `.rs` を数える。1・2・4 つ目はコメントと doctest の行も含み、3・5 つ目は除く。

```text
$ grep -rniE 'metal|vulkan|cuda|dx12|opengl|\bgl(es)?\b|nvidia|geforce|apple|amd|radeon|intel|qualcomm|adreno' crates/upper/src | wc -l
0
$ grep -rniw 'arc' crates/upper/src | grep -vcE 'std::sync::Arc;|Arc::(new|clone)\('
0
$ grep -rnE 'BackendKind::|adapter_name|backend_name|device_type|\.(name|vendor|driver)\b' crates/upper/src | grep -vcE ':[0-9]+: *//'
0
$ grep -rhiE 'fandhe[-_](ai|3d|db)|vector[-_]db' crates/upper/src
//! 上位ライブラリ（fandhe-ai・vector-db・fandhe-3d）が使う入口。`fandhe-silicon-core` の
$ grep -rhE '\.(backend|diagnostics|info)\(\)' crates/upper/src | grep -v '^ *//'
        self.adapter.info()
                backend: self.device.backend(),
                backend: self.device.backend(),
        self.device.diagnostics()
        self.device.backend()
```

- 2 つ目のコマンドは、ベンダーの製品の名前と同じ綴りの、標準の型 `Arc` の行を除いて数える。
- 上位ライブラリの名前は、crate の説明の 1 行にだけある。
- `backend()` を呼ぶのは、`Unsupported` の `backend` の欄を埋める所と、値のまま返す `UpperDevice::backend` だけ。値を条件に使う行は無い。

## 確かめ方

```text
cargo test -p fandhe-silicon-upper --locked --test upper_capability --test upper_adapter_info
cargo test -p fandhe-silicon-upper --locked --features sync-request --test upper_adapter_info
RUSTC_BOOTSTRAP=1 cargo test -p fandhe-silicon-upper --locked --doc
make upper-source-check
make upper-layer-check
```

## 関連

- [upper-compute-path](upper-compute-path.md)
- [upper-instance](upper-instance.md)
