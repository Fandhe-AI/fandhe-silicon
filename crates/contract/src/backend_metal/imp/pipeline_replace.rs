//! 作成済みのパイプラインの中身の差し替え（TASK-1772 のポインタ）。feature `hot-reload` の下だけで組む。
//!
//! 作成と同じ `build_pipeline`・`build_pipeline_checked` を呼び、`place` に `place_replacement` を渡す。

use super::super::check_replaceable;
use super::*;

impl Pipelines {
    /// 台帳と 3 つの表の `id` の項目を、1 つの錠の区間で書き換える。出どころには `Caller` を書く。
    ///
    /// `Err` を返すのは最初の台帳の `replace` だけで、そのときは何も変えていない。`id` が表にあることは呼ぶ側が照らす。
    fn swap(&mut self, op: &'static str, id: u64, new: NewContents) -> Result<(), ContractError> {
        let origin = PipelineOrigin::Caller;
        self.artifacts
            .replace(
                id,
                PipelineArtifact::new(new.entry.clone(), origin, new.validated),
            )
            .map_err(|_| ContractError::BackendFailure {
                op,
                backend: BACKEND,
                detail: "the pipeline artifact cannot be stored".into(),
            })?;
        self.map.insert(id, new.entry);
        self.entry_names.insert(id, new.entry_name);
        self.origins.insert(id, origin);
        Ok(())
    }
}

/// 差し替えの後の中身。
struct NewContents {
    entry: ComputeEntry,
    entry_name: String,
    /// 検証を有効にして作ったか。
    validated: bool,
}

impl MetalDevice {
    /// `replace_pipeline`・`replace_pipeline_checked` の本体。宣言を照らすのは `declared` が `Some` のときだけ。
    ///
    /// パイプラインの表の錠は、いまの配置と印を読むブロックの中だけで持つ。
    pub(super) fn replace_pipeline_with(
        &self,
        op: &'static str,
        pipeline: &PipelineHandle,
        input: PipelineInput<'_>,
        declared: Option<&[OperandSpec<'_>]>,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        let generation = self.current_generation();
        if pipeline.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let id = pipeline.__backend_id();
        let (layout, validated) = {
            let pipelines = self.lock_pipelines();
            let Some((_, current)) = pipelines.artifacts.current(id) else {
                return Err(ContractError::InvalidArgument(
                    "pipeline handle is not in this device's table".into(),
                ));
            };
            check_replaceable(current.origin)?;
            (Arc::clone(&current.entry.1), current.is_validated())
        };
        check_requirements(self, pipeline.__backend_requirements())?;
        #[cfg(feature = "shader-validation")]
        if validated {
            self.check_validation_available(op)?;
        }

        let place =
            |state, function: &ProtocolObject<dyn MTLFunction>, wgsl: Option<WgslDispatch>| {
                let new = NewContents {
                    entry_name: Self::entry_name_of(function, wgsl.as_ref()),
                    entry: (state, Arc::clone(&layout), wgsl.map(Arc::new)),
                    validated,
                };
                self.place_replacement(op, id, generation, new)
            };
        match declared {
            None => self.build_pipeline(
                input,
                &layout,
                |function| {
                    #[cfg(feature = "shader-validation")]
                    if validated {
                        return self.validated_state(op, function);
                    }
                    self.pipeline_state(function, None)
                },
                place,
            ),
            Some(declared) => self.build_pipeline_checked(
                input,
                &layout,
                declared,
                |function| {
                    #[cfg(feature = "shader-validation")]
                    if validated {
                        return self.reflect_validated(op, function);
                    }
                    self.reflect_function(function)
                },
                place,
            ),
        }
    }

    /// 作った中身を `swap` で置き、`release_artifacts` を呼ぶ。device のロストを見たか世代が変わっていれば、置かずに `DeviceLost`。
    fn place_replacement(
        &self,
        op: &'static str,
        id: u64,
        generation: u64,
        new: NewContents,
    ) -> Result<(), ContractError> {
        // `check_not_lost` は利用者の callback を呼びうる。下の錠の区間では呼ばない。
        self.check_not_lost()?;
        let mut pipelines = self.lock_pipelines();
        if self.loss_seen.load(Ordering::Acquire)
            || self.lost.is_lost()
            || self.current_generation() != generation
        {
            drop(pipelines);
            self.check_not_lost()?;
            return super::super::lost_result(true, self.current_generation());
        }
        pipelines.swap(op, id, new)?;
        self.release_artifacts(&mut pipelines);
        Ok(())
    }
}
