//! GL の背後実装の WGL の側の子モジュール（Windows の target と、試験のビルド）。
//!
//! `context` と `window` は WGL と Win32 の関数を持たず、呼び出しを trait で受ける。宣言と番地の読み込みは、
//! Windows の target だけの `system` にある。呼ぶ製品のコードは無い。

// Windows の試験のビルドでも、`system` の宣言は使われない。
#![cfg_attr(
    any(not(test), target_os = "windows"),
    expect(
        dead_code,
        reason = "no product code creates a GL instance on Windows yet"
    )
)]

mod context;
#[cfg(target_os = "windows")]
mod system;
mod window;

use fandhe_silicon_core::error::ContractError;

/// WGL の経路が開くライブラリ。先頭が GL の実装で、ほかは Win32 の関数を持つ。
const LIBRARIES: [&str; 4] = ["opengl32.dll", "gdi32.dll", "user32.dll", "kernel32.dll"];

/// `LIBRARIES` を順に開く。1 つでも開けなければ、そこで失敗にする。
fn open_libraries<L>(
    mut open: impl FnMut(&'static str) -> Result<L, String>,
) -> Result<[L; 4], ContractError> {
    let mut one = |name: &'static str| {
        open(name).map_err(|cause| {
            let step = match name {
                "opengl32.dll" => "unable to load the OpenGL library",
                _ => "unable to load a system library",
            };
            ContractError::DeviceUnavailable(format!("{step}: {name}: {cause}"))
        })
    };
    let [gl, gdi, user, kernel] = LIBRARIES;
    Ok([one(gl)?, one(gdi)?, one(user)?, one(kernel)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    // GL-32
    #[test]
    fn a_library_that_is_not_opened_is_reported_by_name() {
        assert_eq!(open_libraries(Ok).unwrap(), LIBRARIES);
        for (missing, step) in [
            ("opengl32.dll", "unable to load the OpenGL library"),
            ("user32.dll", "unable to load a system library"),
        ] {
            let failure = open_libraries(|name| match name == missing {
                true => Err("not found".into()),
                false => Ok(name),
            })
            .unwrap_err();
            let ContractError::DeviceUnavailable(text) = failure else {
                panic!("{failure:?}");
            };
            assert!(text.starts_with(step) && text.contains(missing), "{text}");
        }
    }
}
