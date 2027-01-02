//! コンパイル済みの `metallib` から compute の関数を作る（TASK-1680 のポインタ）。
//!
//! `compile_function` が `PipelineInput::Metallib` を渡して呼ぶ。関数を取り出すところは、feature `artifact-inspection` の
//! ファイルのパスを受ける口と分け合う。MSL のソースからはコンパイルしない。

use super::*;
use crate::metal_cache_scratch::{with_temporary_file, without_scratch_path};
use crate::metallib_check::check_metallib;

/// 一時の置き場に書くファイルの名前。
const FILE_NAME: &str = "library.metallib";

/// `metallib` の拒否の値。
fn rejected(reason: String) -> ContractError {
    ContractError::ArtifactRejected {
        kind: "metallib",
        reason,
    }
}

impl MetalDevice {
    /// `bytes` を一時ファイルに書いて読み込み、`entry_point` の関数を取り出す。
    ///
    /// 先に `check_metallib` で中身を照らし、通らなければファイルも作らず Metal にも渡さずに
    /// `ArtifactRejected { kind: "metallib" }` を返す。
    /// 一時ファイルは読み込みが戻った直後、関数を取り出す前に消す。作る・書く・消すの失敗は `BackendFailure`、
    /// 読み込みの拒否は `ArtifactRejected { kind: "metallib" }` で、どちらの文にも一時ファイルのパスを載せない。
    pub(super) fn function_from_metallib(
        &self,
        bytes: &[u8],
        entry_point: &str,
    ) -> Result<Retained<ProtocolObject<dyn MTLFunction>>, ContractError> {
        check_metallib(bytes)
            .map_err(|why| rejected(format!("metallib format check failed: {why}")))?;
        let library = with_temporary_file(FILE_NAME, bytes, |file| {
            self.load_metallib(file, |e| {
                without_scratch_path(&describe(e), file).unwrap_or_else(|| error_number(e))
            })
        })
        .map_err(|detail| ContractError::BackendFailure {
            op: "create_pipeline",
            backend: BACKEND,
            detail,
        })??;
        metallib_function(&library, entry_point)
    }

    /// 絶対パス `path` の `metallib` を読み込む。失敗の文は `describe_error` が作る。
    pub(super) fn load_metallib(
        &self,
        path: &str,
        describe_error: impl FnOnce(&objc2_foundation::NSError) -> String,
    ) -> Result<Retained<ProtocolObject<dyn MTLLibrary>>, ContractError> {
        self.device
            .newLibraryWithURL_error(&NSURL::fileURLWithPath(&NSString::from_str(path)))
            .map_err(|e| rejected(format!("metallib loading failed: {}", describe_error(&e))))
    }
}

/// `library` から、compute のパイプライン状態に渡せる `entry_point` の関数を取り出す。
///
/// 名前が無い・compute の関数でない・必須の function constant を宣言する（値を渡す口が無い）ときは
/// `ArtifactRejected { kind: "metallib" }`。種類の合わない関数は、パイプライン状態の作成に渡す前に拒む。
pub(super) fn metallib_function(
    library: &ProtocolObject<dyn MTLLibrary>,
    entry_point: &str,
) -> Result<Retained<ProtocolObject<dyn MTLFunction>>, ContractError> {
    let name = NSString::from_str(entry_point);
    let function = library.newFunctionWithName(&name).ok_or_else(|| {
        rejected(format!(
            "entry point `{entry_point}` was not found in the metallib"
        ))
    })?;
    if function.functionType() != MTLFunctionType::Kernel {
        return Err(rejected(format!(
            "entry point `{entry_point}` is not a kernel function"
        )));
    }
    let declared = declared_function_constants(&function);
    check_required_function_constants("metallib", &declared, &[])?;
    if !needs_specialization(false, &declared) {
        return Ok(function);
    }
    // 省略可能な定数だけを宣言する関数も、空の値で特殊化した関数でないとパイプライン状態を作れない。
    library
        .newFunctionWithName_constantValues_error(&name, &MTLFunctionConstantValues::new())
        .map_err(|e| {
            rejected(format!(
                "metallib function specialization failed: {}",
                describe_artifact_error(&e)
            ))
        })
}
