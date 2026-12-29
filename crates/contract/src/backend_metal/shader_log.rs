//! シェーダーのログの、レベルの写し・本文の写し・バッファの大きさの照らし・受け皿の表（TASK-1567 のポインタ）。
//!
//! 呼び出し元は `imp` の中のログの状態の作成と、Metal が呼ぶ関数。Objective-C の型を持たず、device に触らない。

use std::sync::{Arc, Mutex, MutexGuard};

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel};
use fandhe_silicon_core::diagnostic_message::{
    DiagnosticMessage, DiagnosticMessageRouter, LogKind, MESSAGE_BODY_LIMIT, SHADER_LOG,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::CacheKey;
use fandhe_silicon_core::hash::sha256_u64;
use fandhe_silicon_core::instance::ShaderLogOptions;

use super::{MetalCapabilitySnapshot, metal_capability_of};

/// Metal のログのバッファの大きさの下限（バイト）。
pub(super) const MIN_BUFFER_BYTES: u32 = 1024;

/// ログを同時に受け取れる device の数。
pub(super) const SINK_LIMIT: usize = 16;

/// `MTLLogLevel` の番号をログの種類に写す。
///
/// 0（指定なし）と知らない番号は、重大度の無いログとして `Info` にする。
pub(super) fn log_kind_of(level: isize) -> LogKind {
    match level {
        1 => LogKind::Verbose,
        4 | 5 => LogKind::Error,
        _ => LogKind::Info,
    }
}

/// 指定から、作るログのバッファの大きさを決める。受け取らない指定は `None`。
///
/// 共有の device は、先に作られた device の受け取り方が後の要求に効いてしまうので、受け取る指定と組めない。
///
/// # Errors
///
/// - 受け取る指定で `shared`: `ContractError::InvalidCombination`
/// - 受け取る指定で、大きさが `ShaderLogOptions::check` か Metal の下限を外れる: `ContractError::InvalidArgument`
pub(super) fn log_buffer_of(
    logs: &ShaderLogOptions,
    shared: bool,
) -> Result<Option<isize>, ContractError> {
    if !logs.enabled {
        return Ok(None);
    }
    if shared {
        return Err(ContractError::InvalidCombination(
            "a shared device cannot receive shader logs".to_owned(),
        ));
    }
    logs.check()?;
    buffer_size_of(logs.buffer_bytes).map(Some)
}

/// ログを受け取れない device の要求を断る値。
pub(super) fn unsupported() -> ContractError {
    ContractError::Unsupported {
        op: "request(shader log)",
        backend: BackendKind::Metal,
    }
}

/// 捕捉した値で `SHADER_LOG` が `S2` でない device を、`Unsupported` で断る。
pub(super) fn check_shader_log_support(
    snapshot: Option<&MetalCapabilitySnapshot>,
) -> Result<(), ContractError> {
    if metal_capability_of(snapshot, SHADER_LOG).level == CapabilityLevel::S2 {
        return Ok(());
    }
    Err(unsupported())
}

/// 指定のバッファの大きさを、Metal へ渡す値にする。Metal の下限に届かないか、`isize` に収まらなければ `InvalidArgument`。
pub(super) fn buffer_size_of(bytes: u32) -> Result<isize, ContractError> {
    if bytes < MIN_BUFFER_BYTES {
        return Err(ContractError::InvalidArgument(format!(
            "shader log buffer size must be at least {MIN_BUFFER_BYTES} bytes on Metal: {bytes}"
        )));
    }
    isize::try_from(bytes).map_err(|_| {
        ContractError::InvalidArgument(format!(
            "shader log buffer size does not fit in isize: {bytes}"
        ))
    })
}

/// `length` 個の UTF-16 の単位のうち、本文に読む数。
///
/// 1 つの単位は UTF-8 で 1 バイト以上になるので、本文の上限より 1 つ多く読めば、超えたことが分かる。
pub(super) fn units_to_read(length: usize) -> usize {
    length.min(MESSAGE_BODY_LIMIT + 1)
}

/// UTF-16 の単位を文字列にする。対にならないサロゲートは U+FFFD になる。
pub(super) fn text_of(units: impl Iterator<Item = u16>) -> String {
    char::decode_utf16(units)
        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// ログを有効にしたコンパイルのキャッシュキー。同じ入力の、ログの無いキーと分ける。
pub(super) fn logging_cache_key(mut key: CacheKey) -> CacheKey {
    let options = format!("{:016x};logging", key.options_hash);
    key.options_hash = sha256_u64(options.as_bytes());
    key
}

/// 受け皿の枠を指す値。Metal が呼ぶ関数には、これだけを持たせる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SinkKey {
    index: usize,
    generation: u64,
}

/// 受け皿の枠。`generation` が `None` の枠は、世代を使い切ったので二度と渡さない。
struct Slot {
    generation: Option<u64>,
    router: Option<Arc<DiagnosticMessageRouter>>,
}

/// device ごとのログの受け皿の表。プロセスの間は解放しない場所に置く。
///
/// 枠を手放した後に届いた関数の呼び出しは、世代が合わないので捨てる。錠の順は 枠 -> `DiagnosticMessageRouter` で、
/// 枠の錠の中から利用者の関数と Metal の API は呼ばない。
pub(super) struct SinkTable<const N: usize> {
    slots: [Mutex<Slot>; N],
}

impl<const N: usize> SinkTable<N> {
    pub(super) const fn new() -> Self {
        Self {
            slots: [const {
                Mutex::new(Slot {
                    generation: Some(0),
                    router: None,
                })
            }; N],
        }
    }

    fn lock(slot: &Mutex<Slot>) -> MutexGuard<'_, Slot> {
        slot.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `key` の枠を、今も `key` の持ち主のものなら返す。
    fn owned(&self, key: SinkKey) -> Option<MutexGuard<'_, Slot>> {
        let slot = Self::lock(self.slots.get(key.index)?);
        (slot.router.is_some() && slot.generation == Some(key.generation)).then_some(slot)
    }

    /// 空いた枠に `router` を置く。空きが無ければ `None`。
    pub(super) fn claim(&self, router: Arc<DiagnosticMessageRouter>) -> Option<SinkKey> {
        for (index, slot) in self.slots.iter().enumerate() {
            let mut slot = Self::lock(slot);
            if slot.router.is_none()
                && let Some(generation) = slot.generation
            {
                slot.router = Some(router);
                return Some(SinkKey { index, generation });
            }
        }
        None
    }

    /// 枠を手放す。以後 `key` のログは捨てる。同じ `key` で 2 度呼んでも、2 度目は何もしない。
    pub(super) fn release(&self, key: SinkKey) {
        let router = self.owned(key).and_then(|mut slot| {
            slot.generation = key.generation.checked_add(1);
            slot.router.take()
        });
        // 登録された関数の破棄が走りうるので、枠の錠を放してから落とす。
        drop(router);
    }

    /// `key` の枠に `message` の値を積み、積めたら `true`。利用者の関数は呼ばない。
    ///
    /// `message` は枠が今の持ち主のものであるときだけ、錠の外で呼ぶ。
    pub(super) fn accept(&self, key: SinkKey, message: impl FnOnce() -> DiagnosticMessage) -> bool {
        if self.owned(key).is_none() {
            return false;
        }
        let message = message();
        let slot = self.owned(key);
        match slot.as_ref().and_then(|slot| slot.router.as_ref()) {
            Some(router) => {
                router.enqueue(message);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use fandhe_silicon_core::capability::CapabilityEvidence;
    use fandhe_silicon_core::diagnostic_message::{
        DiagnosticMessageNotify, MESSAGE_RETENTION_LIMIT, MessageSeverity,
    };
    use fandhe_silicon_core::error::UnsupportedReason;

    use super::*;

    fn message(body: &str) -> DiagnosticMessage {
        DiagnosticMessage::from_log(BackendKind::Metal, LogKind::Info, body)
    }

    fn router() -> Arc<DiagnosticMessageRouter> {
        Arc::new(DiagnosticMessageRouter::new())
    }

    fn bodies(router: &DiagnosticMessageRouter) -> Vec<String> {
        let taken = router.take_diagnostic_messages();
        taken
            .messages()
            .iter()
            .map(|m| m.body().to_owned())
            .collect()
    }

    // ERR-71
    #[test]
    fn every_level_maps_to_a_kind_and_never_to_fatal() {
        for (level, kind, severity) in [
            (isize::MIN, LogKind::Info, MessageSeverity::Info),
            (-1, LogKind::Info, MessageSeverity::Info),
            (0, LogKind::Info, MessageSeverity::Info),
            (1, LogKind::Verbose, MessageSeverity::Info),
            (2, LogKind::Info, MessageSeverity::Info),
            (3, LogKind::Info, MessageSeverity::Info),
            (4, LogKind::Error, MessageSeverity::Error),
            (5, LogKind::Error, MessageSeverity::Error),
            (6, LogKind::Info, MessageSeverity::Info),
            (isize::MAX, LogKind::Info, MessageSeverity::Info),
        ] {
            assert_eq!(log_kind_of(level), kind, "{level}");
            assert_eq!(log_kind_of(level).severity(), severity, "{level}");
        }
    }

    // ERR-71
    #[test]
    fn the_key_and_the_request_agree_for_every_family_and_version() {
        let refused = Err(ContractError::Unsupported {
            op: "request(shader log)",
            backend: BackendKind::Metal,
        });
        for apple_family in [None, Some(1), Some(5), Some(6), Some(9)] {
            for msl_version in [None, Some((2, 4)), Some((3, 1)), Some((3, 2)), Some((4, 0))] {
                let snapshot = MetalCapabilitySnapshot {
                    apple_family,
                    bc_texture_compression: true,
                    msl_version,
                };
                let query = metal_capability_of(Some(&snapshot), SHADER_LOG);
                let supported = matches!(apple_family, Some(6 | 9))
                    && matches!(msl_version, Some((3, 2) | (4, 0)));
                let (level, reason, checked) = if supported {
                    (CapabilityLevel::S2, None, Ok(()))
                } else {
                    let reason = Some(UnsupportedReason::NotSupported);
                    (CapabilityLevel::Unsupported, reason, refused.clone())
                };
                assert_eq!(query.level, level, "{snapshot:?}");
                assert_eq!(query.unsupported_reason, reason, "{snapshot:?}");
                assert_eq!(query.evidence, Some(CapabilityEvidence::RuntimeApi));
                assert_eq!(check_shader_log_support(Some(&snapshot)), checked);
            }
        }
        assert_eq!(
            metal_capability_of(None, SHADER_LOG).level,
            CapabilityLevel::S0
        );
        assert_eq!(check_shader_log_support(None), refused);
    }

    // ERR-71
    #[test]
    fn only_an_unshared_logging_request_gets_a_buffer() {
        let mut logs = ShaderLogOptions::default();
        logs.buffer_bytes = 1;
        for shared in [false, true] {
            assert_eq!(log_buffer_of(&logs, shared), Ok(None));
        }
        logs.enabled = true;
        for outside in [0, 1, 1023, ShaderLogOptions::MAX_BUFFER_BYTES + 1, u32::MAX] {
            logs.buffer_bytes = outside;
            let result = log_buffer_of(&logs, false);
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(_))),
                "{outside}: {result:?}"
            );
        }
        logs.buffer_bytes = 4096;
        assert_eq!(log_buffer_of(&logs, false), Ok(Some(4096)));
        assert_eq!(
            log_buffer_of(&logs, true),
            Err(ContractError::InvalidCombination(
                "a shared device cannot receive shader logs".to_owned()
            ))
        );
    }

    // ERR-71
    #[test]
    fn buffer_sizes_below_the_metal_minimum_are_invalid() {
        for bytes in [0, 1, 1023] {
            assert_eq!(
                buffer_size_of(bytes),
                Err(ContractError::InvalidArgument(format!(
                    "shader log buffer size must be at least 1024 bytes on Metal: {bytes}"
                )))
            );
        }
        for (bytes, size) in [(1024, 1024), (1 << 20, 1 << 20), (64 << 20, 64 << 20)] {
            assert_eq!(buffer_size_of(bytes), Ok(size));
        }
    }

    /// 上限の前後の長さで、本文は切った印つきで上限以下になり、読む単位の数は上限より 1 つ多いところで止まる。
    #[test]
    fn long_bodies_are_read_only_up_to_the_limit() {
        for (unit, bytes) in [('a', 1), ('あ', 3), ('\u{1F600}', 4)] {
            let mut encoded = [0; 2];
            let encoded = unit.encode_utf16(&mut encoded);
            for length in [0, 4095, 4096, 4097, 100_000] {
                let whole: Vec<u16> = encoded.iter().copied().cycle().take(length).collect();
                let read = units_to_read(whole.len());
                assert_eq!(read, length.min(4097));
                let text = text_of(whole[..read].iter().copied());
                let message = message(&text);
                assert!(message.body().len() <= 4096);
                assert!(message.body().chars().all(|c| c == unit || c == '\u{FFFD}'));
                if length > 4096 {
                    assert!(message.is_body_truncated(), "{unit} {length}");
                    assert_eq!(message.body().len(), 4096 / bytes * bytes);
                }
            }
        }
    }

    #[test]
    fn unpaired_surrogates_are_replaced() {
        let units = [0x61, 0xD83D, 0x62, 0xDE00, 0xD83D, 0xDE00, 0xD83D];
        assert_eq!(
            text_of(units.into_iter()),
            "a\u{FFFD}b\u{FFFD}\u{1F600}\u{FFFD}"
        );
        assert_eq!(text_of("一行目\n二行目".encode_utf16()), "一行目\n二行目");
    }

    #[test]
    fn the_logging_key_differs_only_in_the_options() {
        let key = |options_hash| CacheKey {
            source_hash: 1,
            compiler_id: "metal",
            compiler_version: 2,
            target: "metal-msl",
            options_hash,
            bounds_checked: true,
            specialization_hash: 3,
            driver_version: Some(4),
        };
        let (a, b) = (logging_cache_key(key(5)), logging_cache_key(key(6)));
        assert_ne!(a.options_hash, 5);
        assert_ne!(a.options_hash, b.options_hash);
        assert_eq!(a, key(a.options_hash));
        assert_eq!(a, logging_cache_key(key(5)));
    }

    // ERR-71
    #[test]
    fn each_sink_receives_only_its_own_messages() {
        let table = SinkTable::<2>::new();
        let (a, b) = (router(), router());
        let key_a = table.claim(Arc::clone(&a)).unwrap();
        let key_b = table.claim(Arc::clone(&b)).unwrap();
        assert_ne!(key_a, key_b);
        assert!(table.accept(key_a, || message("a1")));
        assert!(table.accept(key_b, || message("b1")));
        assert!(table.accept(key_a, || message("a2")));
        assert_eq!(bodies(&a), ["a1", "a2"]);
        assert_eq!(bodies(&b), ["b1"]);
    }

    /// 手放した枠を使い直しても、前の持ち主の鍵では積めず、本文も読まない。
    #[test]
    fn a_stale_key_is_dropped_without_reading_the_body() {
        let table = SinkTable::<1>::new();
        let old = router();
        let stale = table.claim(Arc::clone(&old)).unwrap();
        table.release(stale);
        assert_eq!(Arc::strong_count(&old), 1);
        assert!(!table.accept(stale, || unreachable!()));

        let new = router();
        let key = table.claim(Arc::clone(&new)).unwrap();
        assert!(!table.accept(stale, || unreachable!()));
        // 前の鍵の 2 度目の解放は、今の持ち主の枠を手放さない。
        table.release(stale);
        assert!(table.accept(key, || message("new")));
        assert_eq!(bodies(&new), ["new"]);
        assert!(bodies(&old).is_empty());
    }

    /// 本文を写している間に枠が手放されたら、積まない。枠の錠は持っていないので、止まらない。
    #[test]
    fn a_sink_released_while_the_body_is_read_receives_nothing() {
        let table = SinkTable::<1>::new();
        let old = router();
        let key = table.claim(Arc::clone(&old)).unwrap();
        let new = router();
        let accepted = table.accept(key, || {
            table.release(key);
            table.claim(Arc::clone(&new)).unwrap();
            message("late")
        });
        assert!(!accepted);
        assert!(bodies(&old).is_empty());
        assert!(bodies(&new).is_empty());
    }

    #[test]
    fn a_full_table_refuses_until_a_sink_is_released() {
        let table = SinkTable::<SINK_LIMIT>::new();
        let keys: Vec<SinkKey> = (0..16).map(|_| table.claim(router()).unwrap()).collect();
        assert_eq!(table.claim(router()), None);
        table.release(keys[7]);
        assert_eq!(
            table.claim(router()),
            Some(SinkKey {
                index: 7,
                generation: 1
            })
        );
        assert_eq!(table.claim(router()), None);
    }

    /// 世代を使い切った枠は、巻き戻さずに使わなくする。
    #[test]
    fn an_exhausted_generation_retires_the_slot() {
        let table = SinkTable::<1>::new();
        table.slots[0].lock().unwrap().generation = Some(u64::MAX);
        let key = table.claim(router()).unwrap();
        assert_eq!(key.generation, u64::MAX);
        table.release(key);
        assert_eq!(table.claim(router()), None);
        assert!(!table.accept(key, || unreachable!()));
    }

    /// 登録された関数は、積むときには呼ばれず、表から外したスレッドが枠の錠を放した後に破棄される。
    #[test]
    fn the_registered_function_runs_and_drops_outside_the_slot() {
        struct Reenter(Arc<SinkTable<1>>, Arc<AtomicUsize>);
        impl Drop for Reenter {
            fn drop(&mut self) {
                // 枠の錠を持ったまま落とすと、ここで止まる。
                assert!(self.0.claim(router()).is_some());
                self.1.fetch_add(1, Ordering::SeqCst);
            }
        }
        let table = Arc::new(SinkTable::<1>::new());
        let (called, dropped) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let sink = router();
        let guard = Reenter(Arc::clone(&table), Arc::clone(&dropped));
        let count = Arc::clone(&called);
        sink.set_diagnostic_message_callback(Box::new(move |_| {
            let _ = &guard;
            count.fetch_add(1, Ordering::SeqCst);
        }));
        let key = table.claim(Arc::clone(&sink)).unwrap();
        assert!(table.accept(key, || message("m")));
        assert_eq!(called.load(Ordering::SeqCst), 0);
        sink.deliver_pending();
        assert_eq!(called.load(Ordering::SeqCst), 1);
        drop(sink);
        assert_eq!(dropped.load(Ordering::SeqCst), 0);
        table.release(key);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
    }

    // ERR-74
    /// 配る前に溜まった分は上限までで、超えた分は重大度ごとの件数に出る。別のスレッドから積んでも同じ。
    #[test]
    fn messages_beyond_the_retention_limit_are_counted() {
        let table = SinkTable::<1>::new();
        let sink = router();
        let key = table.claim(Arc::clone(&sink)).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..MESSAGE_RETENTION_LIMIT {
                        assert!(table.accept(key, || message("m")));
                    }
                });
            }
        });
        let taken = sink.take_diagnostic_messages();
        assert_eq!(taken.messages().len(), 64);
        assert_eq!(taken.overflow_count(MessageSeverity::Info), 192);
        assert_eq!(taken.overflow_count(MessageSeverity::Error), 0);
    }
}
