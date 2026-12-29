//! GL の背後実装の WGL の側の子モジュール（Windows の target と、試験のビルド）。
//!
//! 中の子は WGL と Win32 の関数を持たず、呼び出しを trait で受ける。呼ぶ製品のコードは無い。

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "no product code creates a GL instance on Windows yet"
    )
)]

mod context;
