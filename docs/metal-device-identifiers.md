# Metal の device の識別子（TASK-1417）

Metal の背後実装の device が返す `Device::registry_entry_id` と `Device::fingerprint` の所在と振る舞いを置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1417。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 組み立ての関数 | `crates/contract/src/backend_metal.rs` の `fingerprint_of`（device にも Metal の API にも触らない） |
| 値を持つ欄 | 同じファイルの `MetalDevice` の `registry_entry_id`・`fingerprint` |
| 上書き | 同じファイルの `impl Device for MetalDevice` |
| device に触らない試験 | 同じファイルの module `device_identifier_tests` |
| device の要る試験 | `crates/contract/tests/backend_metal_identifiers.rs`（`[[test]]` の feature は `backend-metal`。`target_os = "macos"` で、macOS 以外では 0 件） |

## 振る舞い

- `registry_entry_id` は、`MTLDevice::registryID` の値を持つ `RegistryEntryId` を返す。
- `fingerprint` は、`metal`・`MTLDevice::name` の文字列・`NSProcessInfo` の `operatingSystemVersionString` を、この順に NUL（`\0`）でつないだ文字列の `sha256_u64` を持つ `DeviceFingerprint` を返す。
- 2 つの欄は `MetalDevice::new` が埋め、2 つの操作は欄の値を返す。
- `Shared` の device（`SharedMetalDevice`）は、中の device の値を返す。
- `ScopedDevice` は中の device の値を返し、記録の行に値を書かない（[pipeline-cache-name](./pipeline-cache-name.md)）。

## 対応する試験

| 試験 | device | 照らすこと |
| ---- | ------ | ---------- |
| `fingerprint_of_a_fixed_input_has_the_expected_value` | 不要 | 固定の入力の値 |
| `fingerprint_of_changes_with_the_device_name_or_the_os_version` | 不要 | device 名か版が違えば値が違う |
| `fingerprint_of_separates_the_two_strings` | 不要 | 区切りの位置や引数の順が違えば値が違う |
| `one_device_returns_the_same_identifiers_every_time` | `#[ignore]` | 同じ device の 2 回の呼び出しの値が等しい |
| `two_devices_of_the_default_gpu_return_the_same_identifiers` | `#[ignore]` | `ProductIndependent` の 2 つの device と `Shared` の device の値が等しい |
| `the_identifiers_come_from_the_metal_device_and_the_os_version` | `#[ignore]` | `registryID` と、device 名と OS の版から試験の中で組み立てた値に等しい |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::device_identifier_tests
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_identifiers
make darwin-clippy
```

1 本目はどの OS でも 3 件。2 本目は macOS 以外では `running 0 tests`、macOS では `ignored` の件数が 3 になる。
