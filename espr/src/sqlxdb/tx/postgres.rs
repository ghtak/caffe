//! Named task-local transactions with explicit completion and savepoint
//! nesting.
//!
//! Run database work sequentially within a scope. Do not retain a connection
//! while acquiring another connection or finishing a savepoint in the same
//! slot; reentrant access returns InvalidState. Do not mix these savepoints
//! with SQLx/sqlxdb nested begin calls.
//! Spawned tasks do not inherit the scope. Multiple database commits are not
//! atomic.

use std::collections::HashMap;
use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use sqlx::{PgConnection, Postgres};
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::{Error, Result, sqlxdb};

pub const DEFAULT_TX: &str = "default";
static SAVEPOINT_SEQ: AtomicU64 = AtomicU64::new(1);

/// 단일 PostgreSQL DB의 트랜잭션 실행 편의 메서드.
pub trait DatabaseTxExt {
    /// 새 최상위 Tx를 생성하고 성공 시 커밋, 실패 시 롤백합니다.
    /// 기본 이름은 `default`이며 본문의 오류 타입을 유지합니다.
    /// 기존 컨텍스트에 참여하지 않습니다. savepoint는 [`Savepoint::run`] 또는
    /// [`Savepoint::begin`]을 사용하세요. 같은 DB의 Tx 안에서 재호출하면
    /// 추가 풀 연결이 필요합니다.
    fn with_tx<F, T, E>(&self, fut: F) -> impl Future<Output = std::result::Result<T, E>> + Send
    where
        F: Future<Output = std::result::Result<T, E>> + Send,
        T: Send,
        E: From<Error> + Send;
}

impl DatabaseTxExt for sqlxdb::Database<Postgres> {
    async fn with_tx<F, T, E>(&self, fut: F) -> std::result::Result<T, E>
    where
        F: Future<Output = std::result::Result<T, E>> + Send,
        T: Send,
        E: From<Error> + Send,
    {
        TxScope::with_default(self.tx().await?).run(fut).await
    }
}

struct SavepointEntry {
    id: u64,
    sql_name: String,
}

struct SlotInner {
    tx: Option<sqlxdb::Tx<'static, Postgres>>,
    savepoints: Vec<SavepointEntry>,
}

struct TxSlot {
    name: String,
    inner: Arc<Mutex<SlotInner>>,
    rollback_only: AtomicBool,
    scope_ended: AtomicBool,
}

impl TxSlot {
    fn new(name: String, tx: sqlxdb::Tx<'static, Postgres>) -> Arc<Self> {
        Arc::new(Self {
            name,
            inner: Arc::new(Mutex::new(SlotInner {
                tx: Some(tx),
                savepoints: Vec::new(),
            })),
            rollback_only: AtomicBool::new(false),
            scope_ended: AtomicBool::new(false),
        })
    }
}

type SlotMap = HashMap<String, Arc<TxSlot>>;

tokio::task_local! {
    static TX_SLOTS: Arc<SlotMap>;
}

/// Access to connections in the current task-local transaction scope.
pub struct TxContext;

impl TxContext {
    pub async fn conn() -> Result<TxConn> { Self::conn_for(DEFAULT_TX).await }

    /// Borrow only for the duration of a repository call; return before scope
    /// exit.
    pub async fn conn_for(name: &str) -> Result<TxConn> {
        let slot = Self::get_active_slot(name)?;
        let guard = slot.inner.clone().try_lock_owned().map_err(|_| {
            Error::InvalidState(format!("Transaction '{name}' is already borrowed").into())
        })?;
        if guard.tx.is_none() || slot.scope_ended.load(Ordering::Acquire) {
            return Err(Error::InvalidState(
                format!("Transaction '{name}' is closed").into(),
            ));
        }
        if slot.rollback_only.load(Ordering::Acquire) {
            return Err(Error::InvalidState(
                format!("Transaction '{name}' is rollback-only").into(),
            ));
        }
        Ok(TxConn { guard })
    }

    pub async fn try_conn() -> Result<Option<TxConn>> { Self::try_conn_for(DEFAULT_TX).await }

    /// Returns None when the scope/name is absent or already closed.
    /// An active borrow or rollback-only state returns an error.
    pub async fn try_conn_for(name: &str) -> Result<Option<TxConn>> {
        let Ok(slots) = TX_SLOTS.try_with(Arc::clone) else {
            return Ok(None);
        };
        let Some(slot) = slots.get(name) else {
            return Ok(None);
        };
        if slot.scope_ended.load(Ordering::Acquire) {
            return Ok(None);
        }
        let guard = slot.inner.clone().try_lock_owned().map_err(|_| {
            Error::InvalidState(format!("Transaction '{name}' is already borrowed").into())
        })?;
        if guard.tx.is_none() || slot.scope_ended.load(Ordering::Acquire) {
            return Ok(None);
        }
        if slot.rollback_only.load(Ordering::Acquire) {
            return Err(Error::InvalidState(
                format!("Transaction '{name}' is rollback-only").into(),
            ));
        }
        Ok(Some(TxConn { guard }))
    }

    fn get_active_slot(name: &str) -> Result<Arc<TxSlot>> {
        let slots = TX_SLOTS
            .try_with(Arc::clone)
            .map_err(|_| Error::InvalidState("Transaction scope is not active".into()))?;
        let slot = slots
            .get(name)
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("Transaction '{name}' not found").into()))?;
        if slot.scope_ended.load(Ordering::Acquire) {
            return Err(Error::InvalidState(
                format!("Transaction '{name}' scope has ended").into(),
            ));
        }
        Ok(slot)
    }
}

/// Registered transactions and their execution and completion policy.
#[derive(Default)]
pub struct TxScope {
    slots: SlotMap,
}

impl TxScope {
    /// Create an empty transaction scope.
    pub fn new() -> Self {
        Self {
            slots: HashMap::new(),
        }
    }

    /// Register a transaction under the default name.
    pub fn with_default(tx: sqlxdb::Tx<'static, Postgres>) -> Self {
        let mut slots = HashMap::new();
        slots.insert(
            DEFAULT_TX.to_string(),
            TxSlot::new(DEFAULT_TX.to_string(), tx),
        );
        Self { slots }
    }

    /// 본문 성공 시 전체 커밋, 본문·커밋 실패 시 남은 Tx의 롤백을 시도합니다.
    /// 롤백 실패는 로그에 남기고 원래 오류를 반환합니다.
    /// 여러 DB의 커밋은 원자적이지 않으며, 취소·패닉은 run_with_handle의
    /// 안전망을 사용합니다.
    pub async fn run<F, T, E>(self, fut: F) -> std::result::Result<T, E>
    where
        F: Future<Output = std::result::Result<T, E>>,
        E: From<Error>,
    {
        let (result, mut handle) = self.run_with_handle(fut).await;
        let result = match result {
            Ok(value) => match handle.commit_all().await {
                Ok(()) => Ok(value),
                Err(error) => Err(E::from(error)),
            },
            Err(error) => Err(error),
        };
        if result.is_err()
            && let Err(error) = handle.rollback_all().await
        {
            tracing::error!(error = ?error, "Rollback failed after transaction scope error");
        }
        result
    }

    pub fn add_default(self, tx: sqlxdb::Tx<'static, Postgres>) -> Result<Self> {
        self.add(DEFAULT_TX, tx)
    }

    pub fn add(
        mut self,
        name: impl Into<String>,
        tx: sqlxdb::Tx<'static, Postgres>,
    ) -> Result<Self> {
        let name = name.into();
        if self.slots.contains_key(&name) {
            return Err(Error::InvalidParameter(
                format!("Duplicate transaction name '{name}'").into(),
            ));
        }
        self.slots.insert(name.clone(), TxSlot::new(name, tx));
        Ok(self)
    }

    /// Return the body result and explicit completion handle. No automatic
    /// commit. Cancellation/panic closes all slots and marks them
    /// rollback-only.
    pub async fn run_with_handle<F: Future>(self, fut: F) -> (F::Output, TxHandle) {
        struct ScopeExitGuard {
            slots: Arc<SlotMap>,
            completed: bool,
        }
        impl Drop for ScopeExitGuard {
            fn drop(&mut self) {
                for slot in self.slots.values() {
                    slot.scope_ended.store(true, Ordering::Release);
                    if !self.completed {
                        slot.rollback_only.store(true, Ordering::Release);
                    }
                }
            }
        }
        let slots = Arc::new(self.slots);
        let mut exit = ScopeExitGuard {
            slots: slots.clone(),
            completed: false,
        };
        let result = TX_SLOTS.scope(slots.clone(), fut).await;
        exit.completed = true;
        drop(exit);
        (result, TxHandle { slots })
    }
}

pub struct TxConn {
    guard: OwnedMutexGuard<SlotInner>,
}

impl TxConn {
    pub fn handle(&mut self) -> sqlxdb::Handle<'_, Postgres> {
        self.guard
            .tx
            .as_mut()
            .expect("Transaction closed while borrowed")
            .handle()
    }
}

impl Deref for TxConn {
    type Target = PgConnection;
    fn deref(&self) -> &Self::Target {
        self.guard
            .tx
            .as_ref()
            .expect("Transaction closed while borrowed")
            .as_ref()
    }
}

impl DerefMut for TxConn {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.guard
            .tx
            .as_mut()
            .expect("Transaction closed while borrowed")
            .as_mut()
    }
}

/// A savepoint in the current scope; completion does not commit the root
/// transaction.
#[must_use = "Savepoint must be explicitly released or rolled back, otherwise the parent transaction becomes rollback-only"]
pub struct Savepoint {
    slot: Arc<TxSlot>,
    id: u64,
    finished: bool,
}

impl Savepoint {
    /// `default` 트랜잭션의 세이브포인트에서 실행합니다. [`Self::run_for`]
    /// 참고.
    pub async fn run<F, T, E>(fut: F) -> std::result::Result<T, E>
    where
        F: Future<Output = std::result::Result<T, E>>,
        E: From<Error>,
    {
        Self::run_for(DEFAULT_TX, fut).await
    }

    /// 활성 `name` 트랜잭션에서 실행하며 기본 연결 이름은 바꾸지 않습니다.
    /// 성공 시 세이브포인트 해제, 실패 시 롤백 후 본문 오류를 반환합니다.
    /// 최종 커밋은 바깥 트랜잭션이 담당합니다. 종료 실패·미완료 취소·패닉은
    /// 루트를 rollback-only로 만듭니다. 연결은 호출 전과 본문 종료 전에
    /// 반환하세요.
    pub async fn run_for<F, T, E>(name: &str, fut: F) -> std::result::Result<T, E>
    where
        F: Future<Output = std::result::Result<T, E>>,
        E: From<Error>,
    {
        let savepoint = Self::begin_for(name).await.map_err(E::from)?;
        match fut.await {
            Ok(value) => {
                savepoint.release().await.map_err(E::from)?;
                Ok(value)
            }
            Err(error) => {
                if let Err(rb_err) = savepoint.rollback().await {
                    tracing::error!(
                        tx = %name,
                        error = ?rb_err,
                        "Savepoint rollback failed after nested scope error"
                    );
                }
                Err(error)
            }
        }
    }

    pub async fn begin() -> Result<Self> { Self::begin_for(DEFAULT_TX).await }

    /// Start a savepoint. SQL errors, cancellation during SQL and unfinished
    /// Drop poison the root transaction. Validation failures leave it
    /// unchanged.
    pub async fn begin_for(name: &str) -> Result<Self> {
        let slot = TxContext::get_active_slot(name)?;
        let mut inner = slot.inner.try_lock().map_err(|_| {
            Error::InvalidState(format!("Transaction '{name}' is already borrowed").into())
        })?;
        if slot.scope_ended.load(Ordering::Acquire) || slot.rollback_only.load(Ordering::Acquire) {
            return Err(Error::InvalidState(
                format!("Transaction '{name}' is closed or rollback-only").into(),
            ));
        }
        let tx = inner
            .tx
            .as_mut()
            .ok_or_else(|| Error::InvalidState(format!("Transaction '{name}' is closed").into()))?;
        let id = SAVEPOINT_SEQ.fetch_add(1, Ordering::Relaxed);
        // Arm immediately before SQL: cancellation may leave a savepoint on the
        // server.
        let savepoint = Savepoint {
            slot: slot.clone(),
            id,
            finished: false,
        };
        let sql_name = format!("espr_sp_{id}");
        sqlx::query(sqlx::AssertSqlSafe(format!("SAVEPOINT {sql_name}")))
            .execute(tx.as_mut())
            .await?;
        inner.savepoints.push(SavepointEntry { id, sql_name });
        Ok(savepoint)
    }

    /// Release this savepoint; the outer transaction still owns the final
    /// commit.
    pub async fn release(self) -> Result<()> { self.finish(false).await }
    /// Roll back this savepoint and release it.
    pub async fn rollback(self) -> Result<()> { self.finish(true).await }

    async fn finish(mut self, rollback: bool) -> Result<()> {
        let mut inner = self.slot.inner.try_lock().map_err(|_| {
            Error::InvalidState(
                format!("Transaction '{}' is already borrowed", self.slot.name).into(),
            )
        })?;
        if self.slot.scope_ended.load(Ordering::Acquire) {
            return Err(Error::InvalidState(
                format!("Transaction '{}' scope has ended", self.slot.name).into(),
            ));
        }
        let top = inner
            .savepoints
            .last()
            .filter(|top| top.id == self.id)
            .ok_or_else(|| {
                Error::InvalidState(
                    format!(
                        "Savepoints in '{}' must finish in reverse order",
                        self.slot.name
                    )
                    .into(),
                )
            })?;
        let name = top.sql_name.clone();
        let tx = inner.tx.as_mut().ok_or_else(|| {
            Error::InvalidState(format!("Transaction '{}' is closed", self.slot.name).into())
        })?;
        if rollback {
            sqlx::query(sqlx::AssertSqlSafe(format!("ROLLBACK TO SAVEPOINT {name}")))
                .execute(tx.as_mut())
                .await?;
        }
        sqlx::query(sqlx::AssertSqlSafe(format!("RELEASE SAVEPOINT {name}")))
            .execute(tx.as_mut())
            .await?;
        inner.savepoints.pop();
        self.finished = true;
        Ok(())
    }
}

impl Drop for Savepoint {
    fn drop(&mut self) {
        if !self.finished
            && !self.slot.rollback_only.swap(true, Ordering::AcqRel)
            && !self.slot.scope_ended.load(Ordering::Acquire)
        {
            tracing::warn!(
                tx = %self.slot.name,
                savepoint_id = self.id,
                "Unfinished savepoint dropped; transaction marked rollback-only"
            );
        }
    }
}

/// Explicit completion authority returned by [`TxScope::run_with_handle`].
pub struct TxHandle {
    slots: Arc<SlotMap>,
}

impl TxHandle {
    pub async fn commit(&mut self) -> Result<()> { self.commit_for(DEFAULT_TX).await }

    pub async fn commit_for(&mut self, name: &str) -> Result<()> {
        let slot = self
            .slots
            .get(name)
            .ok_or_else(|| Error::NotFound(format!("Transaction '{name}' not found").into()))?;
        let mut inner = slot.inner.try_lock().map_err(|_| {
            Error::InvalidState(format!("Transaction '{name}' is already borrowed").into())
        })?;
        let rollback = slot.rollback_only.load(Ordering::Acquire) || !inner.savepoints.is_empty();
        let tx = inner
            .tx
            .take()
            .ok_or_else(|| Error::InvalidState(format!("Transaction '{name}' is closed").into()))?;
        inner.savepoints.clear();
        drop(inner);
        if rollback {
            slot.rollback_only.store(true, Ordering::Release);
            tx.rollback().await?;
            return Err(Error::InvalidState(format!("Transaction '{name}' was rolled back because it is rollback-only or has unfinished savepoints").into()));
        }
        tx.commit().await
    }

    pub async fn rollback(&mut self) -> Result<()> { self.rollback_for(DEFAULT_TX).await }

    pub async fn rollback_for(&mut self, name: &str) -> Result<()> {
        let slot = self
            .slots
            .get(name)
            .ok_or_else(|| Error::NotFound(format!("Transaction '{name}' not found").into()))?;
        let mut inner = slot.inner.try_lock().map_err(|_| {
            Error::InvalidState(format!("Transaction '{name}' is already borrowed").into())
        })?;
        let tx = inner
            .tx
            .take()
            .ok_or_else(|| Error::InvalidState(format!("Transaction '{name}' is closed").into()))?;
        inner.savepoints.clear();
        drop(inner);
        tx.rollback().await
    }

    /// Non-atomic, sorted by name; already closed slots are skipped.
    /// Local validation failures leave all transactions unchanged. On any
    /// failure, call rollback_all or drop this handle to roll back remaining
    /// transactions.
    pub async fn commit_all(&mut self) -> Result<()> {
        let mut names: Vec<_> = self.slots.keys().cloned().collect();
        names.sort();
        // Validate every slot before the first irreversible database commit.
        let mut guards = Vec::with_capacity(names.len());
        let mut open_names = Vec::with_capacity(names.len());
        for name in &names {
            let slot = &self.slots[name];
            let inner = slot.inner.try_lock().map_err(|_| {
                Error::InvalidState(format!("Transaction '{name}' is already borrowed").into())
            })?;
            if inner.tx.is_some()
                && (slot.rollback_only.load(Ordering::Acquire) || !inner.savepoints.is_empty())
            {
                return Err(Error::InvalidState(
                    format!("Transaction '{name}' is rollback-only or has unfinished savepoints")
                        .into(),
                ));
            }
            if inner.tx.is_some() {
                open_names.push(name);
            }
            guards.push(inner);
        }
        drop(guards);
        for name in open_names {
            self.commit_for(name).await?;
        }
        Ok(())
    }

    /// Attempt every open slot, returning the first failure after all attempts.
    pub async fn rollback_all(&mut self) -> Result<()> {
        let mut first_error = None;
        let mut names: Vec<_> = self.slots.keys().collect();
        names.sort();
        for name in names {
            let slot = &self.slots[name];
            let result = match slot.inner.try_lock() {
                Err(_) => Err(Error::InvalidState(
                    format!("Transaction '{name}' is already borrowed").into(),
                )),
                Ok(mut inner) => {
                    let tx = inner.tx.take();
                    inner.savepoints.clear();
                    drop(inner);
                    match tx {
                        Some(tx) => tx.rollback().await,
                        None => Ok(()),
                    }
                }
            };
            if let Err(error) = result {
                first_error.get_or_insert(error);
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl Drop for TxHandle {
    fn drop(&mut self) {
        for slot in self.slots.values() {
            slot.rollback_only.store(true, Ordering::Release);
            if let Ok(mut inner) = slot.inner.try_lock() {
                drop(inner.tx.take());
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_sample;
