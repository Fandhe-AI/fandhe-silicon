//! 問合せの組の device の要る試験（TASK-609 のポインタ）。
//!
//! 単体試験のビルドの中にだけ置く。投入の門は単体試験のビルドで開くので、投入して解決先の値を読める。
//! 試験は macOS で `native-blocking-wait` を有効にしたビルドの `device` module にあり、すべて `#[ignore]` 付き。
//! 組の作成が `Unsupported` を返す device では、その答えを照らして終える。

#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::backend_metal::MetalDeviceProvider;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
    use fandhe_silicon_core::execution::{GpuTiming, PipelineStatisticsFlags, SubmitToken};
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    use fandhe_silicon_core::query_set::{
        QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType,
    };

    const LIMIT: Duration = Duration::from_secs(30);
    const DST_BYTES: u64 = 256;

    /// 本体を別のスレッドで流し、上限の時間で打ち切る。device は本体の中で作る。
    fn within(body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(LIMIT) {
            Ok(()) => {
                let _ = handle.join();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {LIMIT:?}")
            }
        }
    }

    fn open(profile: Profile) -> Box<dyn Device> {
        MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .unwrap_or_else(|e| panic!("request failed: {e:?}"))
    }

    fn is_unsupported(e: &ContractError, expected_op: &str) -> bool {
        matches!(
            e,
            ContractError::Unsupported { op, backend: BackendKind::Metal } if *op == expected_op
        )
    }

    /// 組を作る。作成が `Unsupported` を返す device なら `None`。
    fn create_or_none(ops: &dyn QuerySetOps, count: u32) -> Option<QuerySetHandle> {
        match ops.create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, count)) {
            Ok(set) => Some(set),
            Err(e) if is_unsupported(&e, "create_query_set") => None,
            Err(e) => panic!("create_query_set failed: {e:?}"),
        }
    }

    /// 解決先のバッファを作り、0 で埋める（解決が書いた印を 0 以外の値で見分けるため）。
    fn resolve_destination(device: &dyn Device) -> BufferHandle {
        let memory = device.memory();
        let dst = memory
            .allocate(
                DST_BYTES,
                BufferUsage::QUERY_RESOLVE | BufferUsage::DOWNLOAD | BufferUsage::UPLOAD,
            )
            .expect("allocate dst");
        memory
            .upload(&dst, 0, &[0u8; DST_BYTES as usize])
            .expect("upload dst");
        dst
    }

    /// 解決先のバイト列を little-endian の `u64` の列に解く。
    fn ticks(bytes: &[u8]) -> Vec<u64> {
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| u64::from_le_bytes(*c))
            .collect()
    }

    /// 添字 0・1 に書き込み、0..4 を解決する投入を出す。
    fn submit_two_writes_and_resolve(
        device: &dyn Device,
        ops: &dyn QuerySetOps,
        set: &QuerySetHandle,
        dst: &BufferHandle,
    ) -> SubmitToken {
        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        ops.write_timestamp(&mut encoder, set, 0).expect("write 0");
        ops.write_timestamp(&mut encoder, set, 1).expect("write 1");
        ops.resolve_query_set(&mut encoder, set, 0, 4, dst, 0)
            .expect("resolve");
        queue.submit(encoder, &[]).expect("submit")
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn query_sets_is_some_for_both_profiles() {
        within(|| {
            assert!(open(Profile::ComputeOnly).query_sets().is_some());
            #[cfg(feature = "graphics")]
            assert!(open(Profile::Graphics).query_sets().is_some());
        });
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn timestamp_period_is_positive_finite_and_stable() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            match (ops.timestamp_period(), ops.timestamp_period()) {
                (Ok(a), Ok(b)) => {
                    assert!(a.is_finite() && a > 0.0, "{a}");
                    assert_eq!(a, b);
                }
                (Err(a), Err(b)) => {
                    assert!(is_unsupported(&a, "timestamp_period"), "{a:?}");
                    assert!(is_unsupported(&b, "timestamp_period"), "{b:?}");
                }
                other => panic!("period answers differ: {other:?}"),
            }
        });
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn create_reports_type_and_count_and_rejects_others() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            for count in [0, 4097] {
                let r = ops.create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, count));
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            }
            for ty in [
                QueryType::Occlusion,
                QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
            ] {
                let r = ops.create_query_set(&QuerySetDescriptor::new(ty, 4));
                assert!(
                    matches!(&r, Err(e) if is_unsupported(e, "create_query_set")),
                    "{r:?}"
                );
            }
            let Some(set) = create_or_none(ops, 4) else {
                return;
            };
            assert_eq!(set.ty(), QueryType::Timestamp);
            assert_eq!(set.count(), 4);
            ops.destroy(set);
        });
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn labels_are_accepted_and_a_nul_is_rejected() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let mut desc = QuerySetDescriptor::new(QueryType::Timestamp, 2);
            desc.label = Some("a\0b");
            let r = ops.create_query_set(&desc);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            for label in [None, Some(""), Some("名前")] {
                desc.label = label;
                match ops.create_query_set(&desc) {
                    Ok(set) => ops.destroy(set),
                    Err(e) => assert!(is_unsupported(&e, "create_query_set"), "{e:?}"),
                }
            }
        });
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn two_timestamps_resolve_to_nonzero_ascending_ticks() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let Some(set) = create_or_none(ops, 4) else {
                return;
            };
            let dst = resolve_destination(device.as_ref());
            let token = submit_two_writes_and_resolve(device.as_ref(), ops, &set, &dst);
            device
                .queue()
                .wait_blocking(token, None)
                .expect("wait_blocking");
            let bytes = device
                .memory()
                .download_blocking(&dst, 0, 32)
                .expect("download");
            let t = ticks(&bytes);
            assert!(t[0] != 0 && t[1] != 0, "{t:?}");
            assert!(t[1] >= t[0], "{t:?}");
        });
    }

    /// 範囲全体の解決先は 256 の倍数でも、標本を書いた添字 1・2 の区間の解決先は 0 + 8 で 256 の倍数でない。
    /// 解決は投入の完了の後に CPU が解決先へ直接書くので、整列しない位置にも、書いた区間の値だけが届く。
    /// 名前の `staging` は、GPU の解決が一時バッファを経由していた時の名残で、今は経由しない。
    #[test]
    #[ignore = "requires a Metal device"]
    fn written_span_at_an_unaligned_position_goes_through_staging() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let Some(set) = create_or_none(ops, 4) else {
                return;
            };
            let dst = resolve_destination(device.as_ref());
            let queue = device.queue();
            let mut encoder = queue.create_encoder();
            ops.write_timestamp(&mut encoder, &set, 1).expect("write 1");
            ops.write_timestamp(&mut encoder, &set, 2).expect("write 2");
            // 範囲 0..4 の解決先は 0。書いた添字 1・2 の区間の解決先は 8（256 の倍数でない）。0 と 3 の解決先は 0 のまま。
            ops.resolve_query_set(&mut encoder, &set, 0, 4, &dst, 0)
                .expect("resolve");
            let token = queue.submit(encoder, &[]).expect("submit");
            queue.wait_blocking(token, None).expect("wait_blocking");
            let bytes = device
                .memory()
                .download_blocking(&dst, 0, 48)
                .expect("download");
            let t = ticks(&bytes);
            assert_eq!(t[0], 0, "{t:?}");
            assert!(t[1] != 0 && t[2] != 0, "{t:?}");
            assert!(t[2] >= t[1], "{t:?}");
            assert_eq!(t[3], 0, "{t:?}");
            assert_eq!(device.memory().pending_release_count(), Some(0));
        });
    }

    /// 投入せずに捨てた記録先の解決は、何も確保せず、何も残さない。解決は一時バッファを使わないので、次の確保の点で手放す物が無い。
    /// 名前の `staging` は、GPU の解決が一時バッファを経由していた時の名残。
    #[test]
    #[ignore = "requires a Metal device"]
    fn staging_of_a_dropped_encoder_is_released() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let Some(set) = create_or_none(ops, 4) else {
                return;
            };
            let dst = resolve_destination(device.as_ref());
            let queue = device.queue();
            let mut encoder = queue.create_encoder();
            // 添字 1 の区間の解決先は 0 + 8 で整列しない位置（以前は一時バッファを確保した形）。
            ops.write_timestamp(&mut encoder, &set, 1).expect("write 1");
            ops.resolve_query_set(&mut encoder, &set, 0, 4, &dst, 0)
                .expect("resolve");
            drop(encoder);
            // 次の確保が回収の点を通っても、手放す物は無い。
            let probe = device
                .memory()
                .allocate(16, BufferUsage::UPLOAD)
                .expect("allocate");
            device.memory().free(probe);
            assert_eq!(device.memory().pending_release_count(), Some(0));
        });
    }

    /// 計数器の組の有無を 1 行で出す診断。device を取れることだけを照らす。
    #[test]
    #[ignore = "requires a Metal device"]
    fn counter_sets_are_reported() {
        let line = crate::backend_metal::counter_sets_line().expect("default device");
        println!("{line}");
    }

    /// 標本の取り先の境界ごとの対応を 1 行で出す診断。device を取れることだけを照らす。
    #[test]
    #[ignore = "requires a Metal device"]
    fn counter_sampling_support_is_reported() {
        let line = crate::backend_metal::counter_sampling_support_line().expect("default device");
        println!("{line}");
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn unconfirmed_resolve_destination_is_rejected_until_confirmed() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let Some(set) = create_or_none(ops, 4) else {
                return;
            };
            let memory = device.memory();
            let queue = device.queue();
            let dst = resolve_destination(device.as_ref());
            let other = memory
                .allocate(DST_BYTES, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
                .expect("allocate other");
            let token = submit_two_writes_and_resolve(device.as_ref(), ops, &set, &dst);

            let reuse = || {
                let mut encoder = queue.create_encoder();
                memory.copy_buffer_to_buffer(&mut encoder, &dst, 0, &other, 0, 16)?;
                queue.submit(encoder, &[])
            };
            let r = reuse();
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            let r = memory.upload(&dst, 0, &[1; 8]);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            let r = memory.download_blocking(&dst, 0, 8);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");

            queue.wait_blocking(token, None).expect("wait_blocking");
            let second = reuse().expect("reuse after confirmation");
            queue.wait_blocking(second, None).expect("wait second");
            let t = ticks(&memory.download_blocking(&dst, 0, 16).expect("download"));
            assert!(t[0] != 0 && t[1] != 0, "{t:?}");
            memory.upload(&dst, 0, &[2; 8]).expect("upload");
        });
    }

    /// `poll_device`・`wait_device` が完了を返しても、解決先は確かめた状態にならない。その投入の印の `poll`・`poll_ex`・
    /// `wait_blocking` の後は、回収の済んだ投入でも通る。
    #[test]
    #[ignore = "requires a Metal device"]
    fn device_wide_calls_leave_the_destination_unconfirmed() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let Some(set) = create_or_none(ops, 4) else {
                return;
            };
            let memory = device.memory();
            let queue = device.queue();
            for call in 0..3 {
                let dst = resolve_destination(device.as_ref());
                let other = memory
                    .allocate(DST_BYTES, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
                    .expect("allocate other");
                let token = submit_two_writes_and_resolve(device.as_ref(), ops, &set, &dst);
                let is_refused = || {
                    let mut encoder = queue.create_encoder();
                    let submitted = memory
                        .copy_buffer_to_buffer(&mut encoder, &dst, 0, &other, 0, 16)
                        .and_then(|()| queue.submit(encoder, &[]));
                    matches!(submitted, Err(ContractError::InvalidArgument(_)))
                        && matches!(
                            memory.upload(&dst, 0, &[1; 8]),
                            Err(ContractError::InvalidArgument(_))
                        )
                        && matches!(
                            memory.download_blocking(&dst, 0, 8),
                            Err(ContractError::InvalidArgument(_))
                        )
                };
                match call {
                    // 上限は `within` が持つ。
                    0 => {
                        while device.poll_device() == CompletionStateEx::Pending {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                    1 => assert_eq!(device.wait_device(None), Ok(())),
                    _ => assert_eq!(device.wait_device(Some(LIMIT)), Ok(())),
                }
                assert!(is_refused(), "call {call}");
                // 回収の済んだ後に呼び直しても同じ。
                assert_eq!(device.poll_device(), CompletionStateEx::Complete);
                assert_eq!(device.wait_device(None), Ok(()));
                assert!(is_refused(), "call {call}, after the reclaim");

                match call {
                    0 => assert_eq!(queue.poll(token), CompletionState::Complete),
                    1 => assert_eq!(queue.poll_ex(token), CompletionStateEx::Complete),
                    _ => assert_eq!(queue.wait_blocking(token, None), Ok(())),
                }
                let read = memory.download_blocking(&dst, 0, 16);
                assert!(read.is_ok(), "call {call}: {read:?}");
                memory.free(dst);
                memory.free(other);
            }
        });
    }

    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Metal device"]
    fn lost_device_rejects_create_and_write() {
        use fandhe_silicon_core::error::DeviceLostReason;
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let set = create_or_none(ops, 4);
            let mut encoder = device.queue().create_encoder();
            device
                .fault_hooks()
                .expect("fault_hooks")
                .simulate_device_lost(DeviceLostReason::Unknown)
                .expect("simulate loss");
            let generation = device.generation();
            let r = ops.create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 4));
            assert!(
                matches!(r, Err(ContractError::DeviceLost { generation: g }) if g == generation),
                "{r:?}"
            );
            if let Some(set) = set {
                let r = ops.write_timestamp(&mut encoder, &set, 0);
                assert!(
                    matches!(r, Err(ContractError::DeviceLost { generation: g }) if g == generation),
                    "{r:?}"
                );
            }
        });
    }

    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Metal device"]
    fn destroying_a_set_used_by_a_pending_submission_still_completes() {
        use fandhe_silicon_core::error::CompletionState;
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let Some(set) = create_or_none(ops, 2) else {
                return;
            };
            let hooks = device.fault_hooks().expect("fault_hooks");
            let queue = device.queue();
            hooks.arm_gate().expect("arm_gate");
            let mut encoder = queue.create_encoder();
            ops.write_timestamp(&mut encoder, &set, 0).expect("write");
            let token = queue.submit(encoder, &[]).expect("submit");
            assert_eq!(queue.poll(token), CompletionState::Pending);
            ops.destroy(set);
            hooks.open_gate().expect("open_gate");
            queue.wait_blocking(token, None).expect("wait_blocking");
            assert!(create_or_none(ops, 2).is_some());
        });
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn resolved_ticks_and_gpu_timing_have_consistent_structure() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let Some(set) = create_or_none(ops, 4) else {
                return;
            };
            let dst = resolve_destination(device.as_ref());
            let token = submit_two_writes_and_resolve(device.as_ref(), ops, &set, &dst);
            let queue = device.queue();
            queue.wait_blocking(token, None).expect("wait_blocking");
            let bytes = device
                .memory()
                .download_blocking(&dst, 0, 16)
                .expect("download");
            let t = ticks(&bytes);
            assert!(t[0] != 0 && t[1] != 0 && t[1] >= t[0], "{t:?}");
            let GpuTiming::Available {
                start_seconds,
                end_seconds,
            } = queue.gpu_timing(token)
            else {
                panic!("gpu_timing is not available after wait_blocking");
            };
            let timing = end_seconds - start_seconds;
            assert!(timing.is_finite() && timing > 0.0, "{timing}");
            println!("gpu_timing seconds: {timing}");
            // aarch64 の macOS の GPU は Apple の GPU なので、周期が返らなければ失敗にする。
            if cfg!(target_arch = "aarch64") {
                assert_eq!(ops.timestamp_period(), Ok(1.0));
            }
            if let Ok(period) = ops.timestamp_period() {
                let seconds = (t[1] - t[0]) as f64 * period * 1e-9;
                println!("resolved ticks seconds: {seconds}");
                // 2 つの標本は投入の command buffer の中で取るので、その区間に収まる。
                assert!(seconds <= timing, "{seconds} > {timing}: {t:?}");
            }
        });
    }

    /// 解決した値は、完了を確かめた後の投入から見える。
    /// - 標本を添字 0・1 に書いて 0..4 を解決する投入 1 を出し、完了を確かめる（確かめるまで解決先は後の投入に使えない）。
    /// - 投入 2 で解決先の先頭 32 バイトを別のバッファへコピーし、投入 2 の完了を待って読む。
    /// - 期待: 添字 0・1 は 0 でない昇順、書いていない添字 2・3 は 0。
    #[test]
    #[ignore = "requires a Metal device"]
    fn resolved_values_are_visible_to_a_later_submission() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let Some(set) = create_or_none(ops, 4) else {
                return;
            };
            let memory = device.memory();
            let queue = device.queue();
            let dst = resolve_destination(device.as_ref());
            let copy = memory
                .allocate(DST_BYTES, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
                .expect("allocate copy");
            let first = submit_two_writes_and_resolve(device.as_ref(), ops, &set, &dst);
            queue.wait_blocking(first, None).expect("wait first");
            let mut encoder = queue.create_encoder();
            memory
                .copy_buffer_to_buffer(&mut encoder, &dst, 0, &copy, 0, 32)
                .expect("record copy");
            let second = queue.submit(encoder, &[]).expect("submit copy");
            queue.wait_blocking(second, None).expect("wait second");
            let t = ticks(&memory.download_blocking(&copy, 0, 32).expect("download"));
            assert!(t[0] != 0 && t[1] != 0 && t[1] >= t[0], "{t:?}");
            assert_eq!((t[2], t[3]), (0, 0), "{t:?}");
        });
    }

    /// 解決先を 0 以外で埋めて、解決が何を書いたかを見る診断の試験。
    /// - 書き込み 2 つと解決を投入した後と、書き込み無しで解決だけを投入した後の 4 要素を 1 行ずつ出す。
    /// - 値の期待は置かず、読めたことだけを確かめる。
    #[test]
    #[ignore = "requires a Metal device"]
    fn timestamp_resolve_diagnosis_prefilled_destination() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let Some(set) = create_or_none(ops, 4) else {
                return;
            };
            let memory = device.memory();
            let queue = device.queue();
            let prefilled = || {
                let dst = memory
                    .allocate(
                        DST_BYTES,
                        BufferUsage::QUERY_RESOLVE | BufferUsage::DOWNLOAD | BufferUsage::UPLOAD,
                    )
                    .expect("allocate dst");
                memory
                    .upload(&dst, 0, &[0xFFu8; DST_BYTES as usize])
                    .expect("upload dst");
                dst
            };

            let dst = prefilled();
            let token = submit_two_writes_and_resolve(device.as_ref(), ops, &set, &dst);
            queue.wait_blocking(token, None).expect("wait_blocking");
            let bytes = memory.download_blocking(&dst, 0, 32).expect("download");
            println!(
                "timestamp-diagnosis prefill=ff writes=2 ticks={:?}",
                ticks(&bytes)
            );

            // 書き込みの無い問合せの組を作り直し、前の投入の標本が混ざらないようにする。
            let Some(fresh) = create_or_none(ops, 4) else {
                return;
            };
            let dst = prefilled();
            let mut encoder = queue.create_encoder();
            let resolved = ops.resolve_query_set(&mut encoder, &fresh, 0, 4, &dst, 0);
            println!(
                "timestamp-diagnosis prefill=ff writes=0 resolve_recorded={}",
                resolved.is_ok()
            );
            if resolved.is_ok() {
                let token = queue.submit(encoder, &[]).expect("submit");
                queue.wait_blocking(token, None).expect("wait_blocking");
                let bytes = memory.download_blocking(&dst, 0, 32).expect("download");
                println!(
                    "timestamp-diagnosis prefill=ff writes=0 ticks={:?}",
                    ticks(&bytes)
                );
            }
        });
    }

    /// 診断だけの試験。標本を取った添字だけ（0..2）で解決した値を、0..4 で解決した値と並べて出す。値では落ちない。
    #[test]
    #[ignore = "requires a Metal device"]
    fn timestamp_resolve_diagnosis_sampled_range_only() {
        within(|| {
            let device = open(Profile::ComputeOnly);
            let ops = device.query_sets().expect("query_sets");
            let memory = device.memory();
            let queue = device.queue();
            for (label, count) in [("range0to2", 2u32), ("range0to4", 4u32)] {
                let Some(set) = create_or_none(ops, 4) else {
                    return;
                };
                let dst = memory
                    .allocate(
                        DST_BYTES,
                        BufferUsage::QUERY_RESOLVE | BufferUsage::DOWNLOAD | BufferUsage::UPLOAD,
                    )
                    .expect("allocate dst");
                memory
                    .upload(&dst, 0, &[0xFFu8; DST_BYTES as usize])
                    .expect("upload dst");
                let mut encoder = queue.create_encoder();
                ops.write_timestamp(&mut encoder, &set, 0).expect("write 0");
                ops.write_timestamp(&mut encoder, &set, 1).expect("write 1");
                ops.resolve_query_set(&mut encoder, &set, 0, count, &dst, 0)
                    .expect("resolve");
                let token = queue.submit(encoder, &[]).expect("submit");
                queue.wait_blocking(token, None).expect("wait_blocking");
                let bytes = memory.download_blocking(&dst, 0, 32).expect("download");
                println!(
                    "timestamp-diagnosis-{label} resolved={count} ticks={:?}",
                    ticks(&bytes)
                );
            }
        });
    }

    /// 診断だけの試験。標本を取る投入の後に、標本の入れ物を CPU から読んだ値（範囲 0..2 と 0..4）を、
    /// 同じ投入の解決先の値（完了の後に CPU が書いた値）と並べて出す。値では落ちない。
    #[test]
    #[ignore = "requires a Metal device"]
    fn timestamp_cpu_resolve_diagnosis() {
        within(|| {
            for line in crate::backend_metal::timestamp_cpu_resolve_diagnosis_lines() {
                println!("{line}");
            }
        });
    }

    /// 診断だけの試験。標本を取る pass が、何もしないカーネルの代わりに書き込みのカーネルを dispatch する形で標本を取り、
    /// 解決した値とカーネルが書いた値を出す。値では落ちない。
    #[test]
    #[ignore = "requires a Metal device"]
    fn timestamp_writing_kernel_diagnosis() {
        within(|| {
            println!(
                "{}",
                crate::backend_metal::timestamp_writing_kernel_diagnosis_line()
            );
        });
    }
}
