//! `artifact_cache` の利用者が与える保存・読み込みの口を、外の crate が実装したスタブで確かめる試験（TASK-1701 のポインタ）。
//!
//! feature なしで動く。

use std::cell::RefCell;
use std::collections::HashMap;

use fandhe_silicon_core::artifact_cache::{
    CacheStorage, IsolationKey, RejectReason, load_entry, store_entry,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::CacheKey;
use fandhe_silicon_core::hash::sha256_bytes;

/// スタブが持つ 1 件の内容。
#[derive(Clone)]
struct Stored {
    bytes: Vec<u8>,
    sha256: [u8; 32],
}

/// スタブが受けた呼び出し。区画は中身を比べられるようにバイト列で持つ。
#[derive(Debug, PartialEq)]
enum Call {
    Load {
        scope: Vec<u8>,
        key: CacheKey,
    },
    Store {
        scope: Vec<u8>,
        key: CacheKey,
        bytes: Vec<u8>,
        sha256: [u8; 32],
    },
}

/// 区画とキーごとに内容を持ち、呼び出しを順に記録するスタブ。
#[derive(Default)]
struct StubStorage {
    entries: RefCell<HashMap<(Vec<u8>, CacheKey), Stored>>,
    calls: RefCell<Vec<Call>>,
    /// `Some` なら `store` は何も保存せずにこのエラーを返す。
    store_error: Option<ContractError>,
}

impl StubStorage {
    /// 保存した内容を書き換える。内容が無ければ panic する。
    fn edit(&self, scope: &IsolationKey, key: &CacheKey, f: impl FnOnce(&mut Stored)) {
        let mut entries = self.entries.borrow_mut();
        let stored = entries
            .get_mut(&(scope.as_bytes().to_vec(), *key))
            .expect("stored entry");
        f(stored);
    }

    /// 保存したバイト列の `pos` の 1 バイトを反転する。
    fn flip(&self, scope: &IsolationKey, key: &CacheKey, pos: usize) {
        self.edit(scope, key, |stored| stored.bytes[pos] ^= 0xff);
    }

    /// `key` の内容に添えたダイジェストを差し替える（バイト列は触らない）。
    fn overwrite_sha256(&self, scope: &IsolationKey, key: &CacheKey, sha256: [u8; 32]) {
        self.edit(scope, key, |stored| stored.sha256 = sha256);
    }
}

impl CacheStorage for StubStorage {
    fn load(&self, scope: &IsolationKey, key: &CacheKey) -> Option<(Vec<u8>, [u8; 32])> {
        let scope = scope.as_bytes().to_vec();
        self.calls.borrow_mut().push(Call::Load {
            scope: scope.clone(),
            key: *key,
        });
        self.entries
            .borrow()
            .get(&(scope, *key))
            .map(|stored| (stored.bytes.clone(), stored.sha256))
    }

    fn store(
        &self,
        scope: &IsolationKey,
        key: &CacheKey,
        bytes: &[u8],
        sha256: &[u8; 32],
    ) -> Result<(), ContractError> {
        let scope = scope.as_bytes().to_vec();
        self.calls.borrow_mut().push(Call::Store {
            scope: scope.clone(),
            key: *key,
            bytes: bytes.to_vec(),
            sha256: *sha256,
        });
        if let Some(error) = &self.store_error {
            return Err(error.clone());
        }
        let stored = Stored {
            bytes: bytes.to_vec(),
            sha256: *sha256,
        };
        self.entries.borrow_mut().insert((scope, *key), stored);
        Ok(())
    }
}

/// 区画にもキーにもよらず、決めた内容を返すスタブ。
struct FixedStorage(Stored);

impl CacheStorage for FixedStorage {
    fn load(&self, _scope: &IsolationKey, _key: &CacheKey) -> Option<(Vec<u8>, [u8; 32])> {
        Some((self.0.bytes.clone(), self.0.sha256))
    }

    fn store(
        &self,
        _scope: &IsolationKey,
        _key: &CacheKey,
        _bytes: &[u8],
        _sha256: &[u8; 32],
    ) -> Result<(), ContractError> {
        Ok(())
    }
}

/// 基準のキー（ダミーの値）。
fn key() -> CacheKey {
    CacheKey {
        source_hash: 1,
        compiler_id: "compiler-a",
        compiler_version: 2,
        target: "target-a",
        options_hash: 3,
        bounds_checked: true,
        specialization_hash: 4,
        driver_version: Some(5),
    }
}

/// ダミーの区画のキーを作る。
fn scope(bytes: &[u8]) -> IsolationKey {
    IsolationKey::new(bytes).expect("valid isolation key")
}

// ART-153
#[test]
fn store_passes_scope_key_bytes_and_sha256() {
    let storage = StubStorage::default();
    let bytes = b"artifact-bytes";
    store_entry(&storage, &scope(b"scope-a"), &key(), bytes).expect("store");
    assert_eq!(
        *storage.calls.borrow(),
        [Call::Store {
            scope: b"scope-a".to_vec(),
            key: key(),
            bytes: bytes.to_vec(),
            sha256: sha256_bytes(bytes),
        }]
    );
}

#[test]
fn round_trip_returns_the_same_entry() {
    let cases: [&[u8]; 2] = [b"artifact-bytes", b""];
    for bytes in cases {
        let storage = StubStorage::default();
        let a = scope(b"scope-a");
        store_entry(&storage, &a, &key(), bytes).expect("store");
        let entry = load_entry(&storage, &a, &key()).expect("load");
        assert_eq!(entry.key(), &key());
        assert_eq!(entry.bytes(), bytes);
        assert_eq!(entry.sha256(), &sha256_bytes(bytes));
    }
}

// ART-153
#[test]
fn flipped_bytes_are_rejected() {
    let bytes = b"artifact-bytes";
    let a = scope(b"scope-a");
    let fresh = || {
        let storage = StubStorage::default();
        store_entry(&storage, &a, &key(), bytes).expect("store");
        storage
    };
    // 手を加えない保存先は通る（下の拒否が準備の失敗でないことの対照）。
    assert!(load_entry(&fresh(), &a, &key()).is_ok());
    for pos in [0, bytes.len() / 2, bytes.len() - 1] {
        let storage = fresh();
        storage.flip(&a, &key(), pos);
        assert_eq!(
            load_entry(&storage, &a, &key()),
            Err(RejectReason::HashMismatch),
            "flipped position {pos}"
        );
    }
}

#[test]
fn rewritten_sha256_is_rejected() {
    let storage = StubStorage::default();
    let a = scope(b"scope-a");
    store_entry(&storage, &a, &key(), b"artifact-bytes").expect("store");
    storage.overwrite_sha256(&a, &key(), sha256_bytes(b"other-bytes"));
    assert_eq!(
        load_entry(&storage, &a, &key()),
        Err(RejectReason::HashMismatch)
    );
}

#[test]
fn absent_entry_is_a_key_mismatch() {
    let storage = StubStorage::default();
    let a = scope(b"scope-a");
    assert_eq!(
        load_entry(&storage, &a, &key()),
        Err(RejectReason::KeyMismatch)
    );

    store_entry(&storage, &a, &key(), b"artifact-bytes").expect("store");
    let base = key();
    let others = [
        CacheKey {
            source_hash: 100,
            ..base
        },
        CacheKey {
            compiler_id: "compiler-b",
            ..base
        },
        CacheKey {
            compiler_version: 100,
            ..base
        },
        CacheKey {
            target: "target-b",
            ..base
        },
        CacheKey {
            options_hash: 100,
            ..base
        },
        CacheKey {
            bounds_checked: false,
            ..base
        },
        CacheKey {
            specialization_hash: 100,
            ..base
        },
        CacheKey {
            driver_version: None,
            ..base
        },
    ];
    for other in others {
        storage.calls.borrow_mut().clear();
        assert_eq!(
            load_entry(&storage, &a, &other),
            Err(RejectReason::KeyMismatch),
            "requested {other:?}"
        );
        assert_eq!(
            *storage.calls.borrow(),
            [Call::Load {
                scope: b"scope-a".to_vec(),
                key: other,
            }]
        );
    }
}

// ART-153
#[test]
fn another_scope_does_not_see_the_entry() {
    let storage = StubStorage::default();
    let a = scope(b"scope-a");
    let b = scope(b"scope-b");
    store_entry(&storage, &a, &key(), b"bytes-of-a").expect("store a");
    assert_eq!(
        load_entry(&storage, &b, &key()),
        Err(RejectReason::KeyMismatch)
    );
    let entry = load_entry(&storage, &a, &key()).expect("load a");
    assert_eq!(entry.bytes(), b"bytes-of-a");

    store_entry(&storage, &b, &key(), b"bytes-of-b").expect("store b");
    let entry = load_entry(&storage, &a, &key()).expect("load a");
    assert_eq!(entry.bytes(), b"bytes-of-a");
    let entry = load_entry(&storage, &b, &key()).expect("load b");
    assert_eq!(entry.bytes(), b"bytes-of-b");
}

#[test]
fn store_error_is_returned_unchanged() {
    let error = ContractError::AllocationFailed {
        requested_bytes: 14,
    };
    let storage = StubStorage {
        store_error: Some(error.clone()),
        ..StubStorage::default()
    };
    let result = store_entry(&storage, &scope(b"scope-a"), &key(), b"artifact-bytes");
    assert_eq!(result, Err(error));
    assert!(matches!(
        storage.calls.borrow().as_slice(),
        [Call::Store { .. }]
    ));
}

#[test]
fn rejection_does_not_call_the_storage_again() {
    let storage = StubStorage::default();
    let a = scope(b"scope-a");
    let bytes = b"artifact-bytes";
    let only_load = || {
        [Call::Load {
            scope: b"scope-a".to_vec(),
            key: key(),
        }]
    };

    assert_eq!(
        load_entry(&storage, &a, &key()),
        Err(RejectReason::KeyMismatch)
    );
    assert_eq!(*storage.calls.borrow(), only_load());

    store_entry(&storage, &a, &key(), bytes).expect("store");
    storage.flip(&a, &key(), 0);
    storage.calls.borrow_mut().clear();
    assert_eq!(
        load_entry(&storage, &a, &key()),
        Err(RejectReason::HashMismatch)
    );
    assert_eq!(*storage.calls.borrow(), only_load());

    store_entry(&storage, &a, &key(), bytes).expect("store again");
    let entry = load_entry(&storage, &a, &key()).expect("load");
    assert_eq!(entry.bytes(), bytes);
}

#[test]
fn load_trusts_the_storage_for_the_key() {
    let requested = key();
    // `requested` 用でない内容でも、ダイジェストが整合していれば照合は見分けない。
    let bytes = b"bytes-of-another-key".to_vec();
    let storage = FixedStorage(Stored {
        sha256: sha256_bytes(&bytes),
        bytes: bytes.clone(),
    });
    let entry = load_entry(&storage, &scope(b"scope-a"), &requested).expect("load");
    assert_eq!(entry.key(), &requested);
    assert_eq!(entry.bytes(), bytes);
}
