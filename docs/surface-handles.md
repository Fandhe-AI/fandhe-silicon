# 表示先の作成元と表示先の型（TASK-654）

## 記録の所在

private spec 側の記録に従う（ポインタのみ。TASK-654）。

## 所在

どちらも `fandhe-silicon-contract` の feature `graphics` の裏で、`#![forbid(unsafe_code)]` を持つ。

| module | 持つもの |
| ------ | -------- |
| `crates/contract/src/surface_handles.rs` | `RawWindow`・`RawDisplay`・`WindowHandle<'a>`・`DisplayHandle<'a>` |
| `crates/contract/src/surface.rs` | `HasWindowHandle`・`HasDisplayHandle`・`SurfaceSource<'w>`・`Surface<'w>` |

借りたハンドルを作る口は無い。そのため crate の外でハンドルを取り出す trait を実装しても `Ok` を返せず、表示先の作成元は使える形にならない。表示先を作る操作も無い。

## 型の関係

| 型 | 中身 |
| -- | ---- |
| `RawWindow` | `AppKit { ns_view }`・`Wayland { surface }`。番地は null も入る。`#[non_exhaustive]` |
| `RawDisplay` | `AppKit`（値なし）・`Wayland { display }`。`#[non_exhaustive]` |
| `WindowHandle<'a>`・`DisplayHandle<'a>` | 生の値と寿命。欄は非公開で、読む口は `raw()`。`Send`・`Sync` を持たない |
| `HasWindowHandle`・`HasDisplayHandle` | `&self` を借りる間のハンドルを `Result<_, ContractError>` で返す |
| `SurfaceSource<'w>` | ウィンドウと、あればディスプレイ。`Send`・`Sync` を持つ |
| `Surface<'w>` | 下位の表示先・作成元・instance。複製できない。`Send`・`Sync` を持つ |

生の値とハンドルの `Debug` は番地を出さない。`SurfaceSource` と `Surface` の `Debug` は中身を出さない。

作成元の組み立ては次の 3 つで、受ける値は `Send` と `Sync` を持つ型に限る。

| 組み立て | ウィンドウ | ディスプレイ |
| -------- | ---------- | ------------ |
| `from_window` | 借りる | 持たない |
| `from_display_and_window` | 借りる | 借りる |
| `from_window_without_display` | 受け取って持つ | 持たない |

## 誤りの値

作成元の照らしは、背後実装向けの口（文書に出さない `__resolve`）が行う。取り出しの口を 1 回ずつだけ呼び、instance の側のディスプレイも受けて照らし、照らした生の値を返す。誤りはすべて `ContractError::InvalidArgument` で、上の行から順に照らす。

| 順 | 原因 | 文（`surface source: ` の後） |
| -- | ---- | ----------------------------- |
| 1 | ウィンドウを取り出せない | `failed to get the window handle: <元の誤り>` |
| 1 | ディスプレイを取り出せない | `failed to get the display handle: <元の誤り>` |
| 2 | ウィンドウが null | `the window handle is null` |
| 2 | 作成元の側のディスプレイが null | `the display handle of the source is null` |
| 2 | instance の側のディスプレイが null | `the display handle of the instance is null` |
| 3 | Wayland のウィンドウで、どちらの側にもディスプレイが無い | `the window needs a display handle, but neither the source nor the instance has one` |
| 4 | 両方の側にあって値が違う | `the display handles of the source and the instance differ` |
| 5 | ウィンドウとディスプレイの種類が合わない | `the window handle and the display handle are for different window systems` |

AppKit のウィンドウは、ディスプレイが無くてよい。

## 落ちる順

`Surface` が落ちるときは、下位の表示先、作成元（受け取って持つウィンドウを含む）、instance の順に落ちる。欄の並びがこの順を決める。借りたウィンドウは、作成元や表示先より先に手放せない。

## 対応するテスト

| 見るもの | 置き場 |
| -------- | ------ |
| ハンドルの値、`Debug`、3 つの組み立ての照らし、ディスプレイの取り出しの失敗 | `surface_handles.rs` の `mod tests` |
| 原因ごとの誤りの文と順、通る組、ウィンドウの取り出しの失敗、落ちる順、`Send`・`Sync` | `surface.rs` の `mod tests` |
| ハンドルを組み立てられないこと（`E0451`） | `surface_handles.rs` の doctest |
| 借りたウィンドウを先に手放せないこと（`E0505`）、受ける値の制限（`E0277`）、複製できないこと（`E0599`） | `surface.rs` の doctest |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features graphics
make doctest-error-code-check
```
