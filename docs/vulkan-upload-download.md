# Vulkan の背後実装の upload・download_blocking の範囲とあふれの検査（TASK-329）の所在と本リポの現状

TASK-329 の作業のうち、Vulkan の背後実装の `upload`・`download_blocking` が使う用途と範囲の検査の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-329。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の 1 ファイル | `crates/contract/src/backend_vulkan.rs` |
| 関数 | `access_range`・`VulkanDevice::entry_mut`・`upload`・`download_blocking` | `grep -n 'fn access_range\|fn entry_mut\|fn upload\|fn download_blocking' crates/contract/src/backend_vulkan.rs` |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")`。`download_blocking` は feature `native-blocking-wait` の下 | `crates/contract/src/lib.rs` |
| 試験 | 同じファイルの `tests` module の 5 本。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::access_range` |
| 確保・ゼロ化 | [vulkan-buffer-pool.md](./vulkan-buffer-pool.md)（TASK-327） | 同頁 |
| 用途と操作の対応 | [buffer-usage-check.md](./buffer-usage-check.md)（TASK-1796） | 同頁 |

## 境界の入力の試験（1/3）

`access_range` は、記録した用途に操作の役割が要るビットが立っているかを先に照らし、次に範囲を照らす。

| 操作 | 役割 | 要る用途 |
| ---- | ---- | -------- |
| `upload` | `UploadDestination` | `UPLOAD` |
| `download_blocking` | `ReadbackSource` | `DOWNLOAD` |

確保長を 16 とした試験と確かめること。

| 試験 | 確かめること |
| ---- | ------------ |
| `access_range_checks_the_usage_before_the_range` | 用途を範囲より先に照らし、確保長ちょうどまで通し、範囲の超過と `u64` のあふれを拒む |
| `access_range_accepts_the_required_bit_and_rejects_every_other_single_bit` | 2 つの役割で、要る 1 ビットだけと 13 値の和の申告は `Ok((0, 16))`。空の申告と、要るビットを除く 12 値の 1 ビットだけの申告は、操作の名前で始まり `UPLOAD`・`DOWNLOAD` を含む用途の拒否 |
| `access_range_range_boundaries_with_a_sufficient_usage` | 用途が足りるとき、`(8, 8)`・`(0, 16)`・`(16, 0)` は `Ok` で `(8, 16)`・`(0, 16)`・`(16, 16)`。`(8, 9)`・`(17, 0)`・`(u64::MAX, 1)`・`(1, u64::MAX)`・`(u64::MAX - 7, 16)` は `InvalidArgument`。2 つの役割で同じ |
| `access_range_reports_the_usage_rejection_before_the_range` | 用途が `STORAGE` だけで範囲も外れる `(17, 1)`・`(u64::MAX, 1)` は 2 つの役割とも用途の拒否。用途が足りれば同じ入力は `InvalidArgument` |
| `access_range_decides_by_the_recorded_usage_only` | 同じ範囲 `(4, 8)` で、記録の用途だけを替えると、用途の拒否と `Ok((4, 12))` が替わる |

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::access_range
```

`test result: ok. 5 passed` の形で通る。
