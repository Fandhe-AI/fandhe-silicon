//! CUDA の背後実装の、利用者のカーネルを走らせる門（spec TASK-805 のポインタ）と、WGSL の入力の照らしへ要求を渡すことを守る。
//!
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。

/// 照らす CUDA の背後実装のソース。
const SOURCE: &str = include_str!("../src/backend_cuda.rs");

/// `line` と前後の空白を除いて同じ行の数。コメントの行と、ほかの字句に埋まった行は数えない。
fn exact_lines(line: &str) -> usize {
    SOURCE.lines().filter(|l| l.trim() == line).count()
}

/// 製品のビルドで dispatch を含む投入を拒む門が残っていることを、ソースの行の完全一致で守る。
#[test]
fn backend_cuda_dispatch_execution_gate_stays_closed_outside_unit_tests() {
    assert_eq!(
        exact_lines("const DISPATCH_EXECUTION_ENABLED: bool = cfg!(test);"),
        1,
        "dispatch execution must stay disabled in non-test builds"
    );
    assert_eq!(
        exact_lines("check_dispatch_gate(&jobs, DISPATCH_EXECUTION_ENABLED)?;"),
        1,
        "plan must reject recorded dispatches while the gate is closed"
    );
}

/// 製品のビルドで走らせてよい出どころの一覧が空で、投入の照らしがそれを使うことを、ソースの行の完全一致で守る。
#[test]
fn backend_cuda_no_pipeline_origin_runs_in_product_builds() {
    assert_eq!(
        exact_lines("const PRODUCT_RUNNABLE_ORIGINS: &[PipelineOrigin] = &[];"),
        1,
        "no pipeline origin may run in non-test builds"
    );
    assert_eq!(
        exact_lines("|id| pipelines.map.get(&id).map(|entry| entry.origin),"),
        1,
        "plan must look up the origin of every recorded pipeline"
    );
}

/// WGSL の入力の照らしへ、作る操作が受けた選択と能力の要求をそのまま渡し、照らし終えた列を本体へ渡すことを、空白を除いたソースで守る。
#[test]
fn backend_cuda_wgsl_requirements_are_passed_to_the_translation() {
    let code: String = SOURCE.split_whitespace().collect();
    let expected = concat!(
        "matchwgsl_request(&input){Some((source,entry_point,options))=>{",
        "let(translated,merged)=translate_wgsl(self.wgsl_translator(input.kind()),source,entry_point,&options,layout,requirements,self,)?;",
        "self.build_pipeline(translated.as_accepted(),layout,merged,",
    );
    assert_eq!(code.matches(expected).count(), 1);
}

/// 変換の口と、core の変換への呼び出しを、空白を除いたソースで守る。
///
/// - 単体試験のほかのビルドの変換の口は `wgsl_translator_of` で、`Wgsl` だけに `translate_to_cuda_c` を返す
/// - core の変換の呼び出しは、`translate_to_cuda_c` の 1 つだけ
/// - 範囲の検査の有無は `WgslWithOptions` の選択から届く（`Wgsl` の選択は既定）
#[test]
fn backend_cuda_wgsl_translator_takes_only_the_plain_wgsl_input_outside_unit_tests() {
    let code: String = SOURCE.split_whitespace().collect();
    for expected in [
        concat!(
            "fnwgsl_translator(&self,kind:PipelineInputKind)->Option<WgslToCudaC>",
            "{#[cfg(test)]{let_=kind;self.wgsl_translator}#[cfg(not(test))]{wgsl_translator_of(kind)}}",
        ),
        concat!(
            "fnwgsl_translator_of(kind:PipelineInputKind)->Option<WgslToCudaC>",
            "{matchkind{PipelineInputKind::Wgsl=>Some(translate_to_cuda_c),_=>None,}}",
        ),
        concat!(
            "fntranslate_to_cuda_c(validated:&ValidatedCompute,bounds_checks:bool,)->Result<__BackendThreadBoundedCudaC,&'staticstr>",
            "{fandhe_silicon_core::wgsl::__backend_translate_cuda_c_with_thread_bounds(validated,bounds_checks,)}",
        ),
        concat!(
            "PipelineInput::Wgsl{source,entry_point,}=>Some((source,entry_point,WgslOptions::new())),",
            "PipelineInput::WgslWithOptions{source,entry_point,options,}=>Some((source,entry_point,options)),_=>None,",
        ),
        "translate(&validated,options.runtime_checks.bounds_checks()).map_err(rejected)?;",
        // device の要る試験の、範囲の検査なしの投入は、選択つきの入力で作る。
        concat!(
            "letchecks=ShaderRuntimeChecks::checked().with_bounds_checks(false);",
            "run_outside(Some(WgslOptions::new().with_runtime_checks(checks)),outside_one_thread_at_a_time(),",
        ),
        "_=>pipeline_of(&d,&case,options),",
        "d.create_pipeline(input(case.computation,options),&layout)",
        "Some(options)=>PipelineInput::WgslWithOptions{source,entry_point,options,},",
    ] {
        assert_eq!(code.matches(expected).count(), 1, "{expected}");
    }
    // core の変換の呼び出しは上の 1 つだけ。
    assert_eq!(code.matches("__backend_translate_cuda_c").count(), 1);
    // 総数は、起動の引数の列を組み立てる前に、同じ起動の記録・グループの数・大きさから入れる。
    let launch = concat!(
        "fnlaunch_kernel(&self,launch:&mutPreparedLaunch<'_>,grid:[u32;3],)->Result<(),ContractError>",
        "{lettotals=thread_totals(launch.grid,grid,launch.block)?;set_thread_totals(&mutlaunch.args,totals);letmutparams:Vec<*mutc_void>=launch.args",
    );
    assert_eq!(code.matches(launch).count(), 1);
}

/// 倍数でない総数を受けるカーネルを決める印の出どころと、記録の照らしの順を、空白を除いたソースで守る。
///
/// - 印を変換の結果から事実へ写すのは 1 か所で、変換の口を差し込む試験より前のコードに印を真と書く所は無い
/// - 総数を渡す dispatch は、受けた総数をそのまま渡し、切り上げたグループの数で記録する
/// - 印は、パイプラインの表を引いた直後、束縛とグループの数の上限の照らしの前に、同じ引いた値で照らす
#[test]
fn backend_cuda_partial_groups_need_the_mark_of_the_translation() {
    let (product, _) = SOURCE
        .split_once("\nmod wgsl_input_tests {")
        .expect("the tests of the WGSL input");
    let code: String = product.split_whitespace().collect();
    assert!(!code.contains("skips_threads_outside:true"));
    assert_eq!(code.matches("skips_threads_outside=").count(), 1);
    for expected in [
        "facts.skips_threads_outside=kernel.skips_threads_outside;",
        concat!(
            "letgroups=compute_extension::groups_from_threads(threads_per_grid,threads_per_threadgroup)?;",
            "self.record_dispatch(encoder,pipeline,bindings,consts,",
            "DispatchSize::Threads{groups,threads:threads_per_grid,},threads_per_threadgroup,threadgroup_memory,)}",
        ),
        concat!(
            "ContractError::InvalidArgument(\"dispatch_ex:unknownpipeline\".into())})?};",
            "ifletDispatchSize::Threads{threads,..}=size{",
            "letskips=wgsl.as_ref().is_some_and(|facts|facts.skips_threads_outside);",
            "compute_extension::check_partial_groups(threads,threads_per_threadgroup,skips)?;}",
            "letmutusages=",
        ),
        // 投入は、切り上げたグループの数で起動する。
        "LaunchGrid::Direct(grid)|LaunchGrid::Threads{groups:grid,..}=>{Some(grid)}",
        concat!(
            "ifletDispatchSize::Direct{dims,..}|DispatchSize::Threads{groups:dims,..}=size",
            "{check_dispatch_dims(dims,self.limits.max_dispatch_dims)?;}",
        ),
    ] {
        assert_eq!(code.matches(expected).count(), 1, "{expected}");
    }
}
