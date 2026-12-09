use std::collections::HashMap;
use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use sqlx::pool::PoolConnection;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::time::timeout;
use tracing::{debug, error, info, warn};

// ============================================================================
// [설정 영역] 프로젝트에서 사용할 메인 DB 타입을 상단에 한 번만 선언합니다.
// ============================================================================
pub type TargetDb = sqlx::Postgres;
// pub type TargetDb = sqlx::MySql;
// pub type TargetDb = sqlx::Sqlite;

pub type DbPool = sqlx::Pool<TargetDb>;
pub type DbConnection = <TargetDb as sqlx::Database>::Connection;
pub type DbTransaction = sqlx::Transaction<'static, TargetDb>;

const DEFAULT_DB: &str = "default";

// ============================================================================
// 1. 전역 풀 저장소 및 태스크 로컬 컨텍스트
// ============================================================================

static DB_POOLS: OnceLock<HashMap<String, DbPool>> = OnceLock::new();

type TxStack = Vec<TxEntry>;
type ContextMap = HashMap<String, Arc<Mutex<TxStack>>>;

pub struct TxEntry {
    tx: DbTransaction,
    started_at: Instant,
    tx_name: &'static str,
    state: Arc<TxState>,
}

#[derive(Default)]
struct TxState {
    rollback_only: AtomicBool,
    abandoned: AtomicBool,
}

tokio::task_local! {
    static DB_CONTEXT: Arc<Mutex<ContextMap>>;
}

// ============================================================================
// 2. DbManager & DbBuilder
// ============================================================================

pub struct DbManager;

pub struct DbBuilder {
    pools: HashMap<String, DbPool>,
}

impl DbBuilder {
    /// 기본("default") DB 풀 등록
    pub fn default_pool(mut self, pool: DbPool) -> Self {
        self.pools.insert(DEFAULT_DB.to_string(), pool);
        self
    }

    /// 이름을 지정하여 추가 DB 풀 등록 (예: "replica", "billing")
    pub fn add_pool(mut self, name: impl Into<String>, pool: DbPool) -> Self {
        self.pools.insert(name.into(), pool);
        self
    }

    /// 초기화 확정
    pub fn build(self) {
        if DB_POOLS.set(self.pools).is_err() {
            warn!("DbManager is already initialized");
        }
    }
}

impl DbManager {
    /// 다중 DB 초기화용 빌더 생성
    pub fn builder() -> DbBuilder {
        DbBuilder {
            pools: HashMap::new(),
        }
    }

    /// 단일 DB만 사용할 경우의 단축 초기화 메서드
    pub fn init(pool: DbPool) { Self::builder().default_pool(pool).build(); }

    #[inline]
    fn get_pool(db_name: &str) -> &'static DbPool {
        DB_POOLS
            .get()
            .expect("DbManager is not initialized. Call DbManager::init() first.")
            .get(db_name)
            .unwrap_or_else(|| panic!("Database pool '{}' not found", db_name))
    }

    /// 특정 DB 이름에 해당하는 트랜잭션 스택 홀더 조회/생성
    async fn get_stack(db_name: &str) -> Option<Arc<Mutex<TxStack>>> {
        let ctx_arc = DB_CONTEXT.try_with(|arc| arc.clone()).ok()?;
        let mut ctx = ctx_arc.lock().await;
        Some(
            ctx.entry(db_name.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(Vec::new())))
                .clone(),
        )
    }

    /// 기본("default") DB 커넥션 획득
    pub async fn conn() -> crate::Result<DbConn> { Self::conn_for(DEFAULT_DB).await }

    /// 특정 이름의 DB 커넥션 획득 (예: DbManager::conn_for("replica").await?)
    pub async fn conn_for(db_name: &str) -> crate::Result<DbConn> {
        if let Some(stack_arc) = Self::get_stack(db_name).await {
            let guard = stack_arc.lock_owned().await;
            if guard
                .iter()
                .any(|entry| entry.state.abandoned.load(Ordering::Acquire))
            {
                return Err(crate::Error::InvalidState(
                    "Transaction owner was dropped without completion".into(),
                ));
            }
            if !guard.is_empty() {
                return Ok(DbConn::Tx(guard));
            }
        }
        let conn = Self::get_pool(db_name).acquire().await?;
        Ok(DbConn::Pool(conn))
    }

    /// 트랜잭션 컨텍스트를 엽니다. 이미 열려 있다면 재사용합니다.
    /// 컨텍스트 종료 시 미완료된 트랜잭션이 남아있다면 명시적으로 async
    /// rollback을 수행합니다. 취소·패닉 시에는 SQLx 트랜잭션의 Drop 롤백에
    /// 의존합니다.
    ///
    /// 같은 컨텍스트에서 DB 작업은 순차 실행해야 합니다. `join!`, `try_join!`,
    /// `select!` 등으로 연결·트랜잭션 사용 범위를 겹치는 실행은 지원하지
    /// 않습니다. `tokio::spawn`에는 컨텍스트가 자동 전파되지 않습니다.
    pub async fn with_db<F: Future>(f: F) -> F::Output {
        if DB_CONTEXT.try_with(|_| ()).is_ok() {
            return f.await;
        }

        let ctx_arc = Arc::new(Mutex::new(HashMap::new()));
        let res = DB_CONTEXT.scope(ctx_arc.clone(), f).await;

        let mut ctx = ctx_arc.lock().await;
        for (db_name, stack_arc) in ctx.drain() {
            let mut stack = stack_arc.lock().await;
            while let Some(entry) = stack.pop() {
                warn!(
                    db = %db_name,
                    tx_name = entry.tx_name,
                    "Cleaning up dangling transaction at with_db exit"
                );
                if let Err(e) = entry.tx.rollback().await {
                    error!(db = %db_name, tx_name = entry.tx_name, error = ?e, "Rollback failed");
                }
            }
        }
        res
    }

    /// DB 컨텍스트 보장 + 트랜잭션 시작 + Ok면 자동 커밋 / Err면 자동 롤백을 한
    /// 번에 실행합니다.
    ///
    /// 같은 컨텍스트의 DB 작업을 병렬 분기로 실행하지 마세요.
    /// 실행 제약과 취소 시 정리는 [`Self::with_db`]를 참고하세요.
    pub async fn with_tx<F, Fut, T, E>(opts: TxOptions, f: F) -> Result<T, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, E>>,
        E: From<crate::Error>,
    {
        Self::with_db(async move {
            let tx = TxGuard::begin_with(opts).await?;
            match f().await {
                Ok(val) => {
                    tx.commit().await?;
                    Ok(val)
                }
                Err(err) => {
                    let _ = tx.rollback().await;
                    Err(err)
                }
            }
        })
        .await
    }
}

// ============================================================================
// 3. 통합 커넥션 래퍼 (DbConn)
// ============================================================================

pub enum DbConn {
    Tx(OwnedMutexGuard<TxStack>),
    Pool(PoolConnection<TargetDb>),
}

impl Deref for DbConn {
    type Target = DbConnection;

    fn deref(&self) -> &Self::Target {
        match self {
            DbConn::Tx(guard) => &guard.last().expect("Tx stack empty").tx,
            DbConn::Pool(conn) => conn,
        }
    }
}

impl DerefMut for DbConn {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            DbConn::Tx(guard) => &mut guard.last_mut().expect("Tx stack empty").tx,
            DbConn::Pool(conn) => conn,
        }
    }
}

// ============================================================================
// 4. 전파 속성, 옵션 및 RAII 트랜잭션 가드 (TxGuard)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Propagation {
    /// 기존 트랜잭션이 있으면 참여하고, 없으면 새로 시작 (기본값)
    Required,
    /// 기존 트랜잭션을 잠시 보류하고 항상 독립된 새 트랜잭션 시작
    RequiresNew,
}

#[derive(Debug, Clone)]
pub struct TxOptions {
    pub db_name: &'static str,
    pub propagation: Propagation,
    pub timeout: Option<Duration>,
    pub tx_name: &'static str,
}

impl Default for TxOptions {
    fn default() -> Self {
        Self {
            db_name: DEFAULT_DB,
            propagation: Propagation::Required,
            timeout: Some(Duration::from_secs(30)),
            tx_name: "anonymous_tx",
        }
    }
}

impl TxOptions {
    pub fn new(tx_name: &'static str) -> Self {
        Self {
            tx_name,
            ..Default::default()
        }
    }

    pub fn db(mut self, db_name: &'static str) -> Self {
        self.db_name = db_name;
        self
    }

    pub fn propagation(mut self, propagation: Propagation) -> Self {
        self.propagation = propagation;
        self
    }

    pub fn timeout(mut self, duration: Duration) -> Self {
        self.timeout = Some(duration);
        self
    }
}

pub struct TxGuard {
    db_name: &'static str,
    stack_index: Option<usize>,
    finished: bool,
    tx_name: &'static str,
    stack: Arc<Mutex<TxStack>>,
    state: Arc<TxState>,
}

impl TxGuard {
    /// 기본("default") DB 트랜잭션 시작
    pub async fn begin() -> crate::Result<Self> { Self::begin_with(TxOptions::default()).await }

    /// 특정 이름의 DB 트랜잭션 시작 단축 메서드
    pub async fn begin_for(db_name: &'static str) -> crate::Result<Self> {
        Self::begin_with(TxOptions::default().db(db_name)).await
    }

    /// 커스텀 옵션으로 트랜잭션 시작
    pub async fn begin_with(opts: TxOptions) -> crate::Result<Self> {
        let stack_arc = DbManager::get_stack(opts.db_name)
            .await
            .expect("DB_CONTEXT missing. Wrap entrypoint with #[with_db] or DbManager::with_db()");

        let mut stack = stack_arc.lock().await;

        if stack
            .iter()
            .any(|entry| entry.state.abandoned.load(Ordering::Acquire))
        {
            return Err(crate::Error::InvalidState(
                "Transaction owner was dropped without completion".into(),
            ));
        }

        if opts.propagation == Propagation::Required && !stack.is_empty() {
            debug!(
                db = opts.db_name,
                tx_name = opts.tx_name,
                depth = stack.len(),
                "Joining existing transaction"
            );
            return Ok(Self {
                db_name: opts.db_name,
                stack_index: None,
                finished: false,
                tx_name: opts.tx_name,
                stack: stack_arc.clone(),
                state: stack.last().expect("Tx stack empty").state.clone(),
            });
        }

        let begin_fut = DbManager::get_pool(opts.db_name).begin();
        let tx = match opts.timeout {
            Some(dur) => timeout(dur, begin_fut)
                .await
                .map_err(|_| sqlx::Error::PoolTimedOut)??,
            None => begin_fut.await?,
        };

        let idx = stack.len();
        let state = Arc::new(TxState::default());
        stack.push(TxEntry {
            tx,
            started_at: Instant::now(),
            tx_name: opts.tx_name,
            state: state.clone(),
        });

        debug!(
            db = opts.db_name,
            tx_name = opts.tx_name,
            propagation = ?opts.propagation,
            depth = idx + 1,
            "Transaction started"
        );

        Ok(Self {
            db_name: opts.db_name,
            stack_index: Some(idx),
            finished: false,
            tx_name: opts.tx_name,
            stack: stack_arc.clone(),
            state,
        })
    }

    /// 명시적 커밋
    pub async fn commit(mut self) -> crate::Result<()> {
        let Some(idx) = self.stack_index else {
            if self.state.abandoned.load(Ordering::Acquire) {
                return Err(crate::Error::InvalidState(
                    "Transaction owner was dropped without completion".into(),
                ));
            }
            self.finished = true;
            return Ok(());
        };

        let entry = self.pop_entry(idx).await?;
        self.finished = true;
        let elapsed = entry.started_at.elapsed();

        // [핵심] 하위 참여자가 롤백 마킹을 찍어두었다면 커밋 대신 강제
        // 롤백!
        if entry.state.rollback_only.load(Ordering::Acquire) {
            warn!(
                db = self.db_name,
                tx_name = entry.tx_name,
                "Transaction marked as rollback-only; rolling back instead of committing"
            );
            entry.tx.rollback().await?;
            return Err(crate::Error::InvalidState(
                "Transaction rolled back because it has been marked as rollback-only".into(),
            ));
        }

        entry.tx.commit().await?;
        info!(
            db = self.db_name,
            tx_name = entry.tx_name,
            ?elapsed,
            "Transaction committed"
        );
        Ok(())
    }

    /// 명시적 비동기 롤백
    pub async fn rollback(mut self) -> crate::Result<()> {
        let Some(idx) = self.stack_index else {
            // 현재 최상단이 아니라 실제 참여한 트랜잭션을 실패로 표시합니다.
            self.state.rollback_only.store(true, Ordering::Release);
            self.finished = true;
            return Ok(());
        };

        // 주인(Some(idx))이면 실제 DB 롤백 수행
        let entry = self.pop_entry(idx).await?;
        self.finished = true;
        let elapsed = entry.started_at.elapsed();
        entry.tx.rollback().await?;
        info!(
            db = self.db_name,
            tx_name = entry.tx_name,
            ?elapsed,
            "Transaction rolled back"
        );
        Ok(())
    }

    async fn pop_entry(&self, expected_idx: usize) -> crate::Result<TxEntry> {
        let mut stack = self.stack.lock().await;
        if stack.len() != expected_idx + 1
            || !stack
                .last()
                .is_some_and(|entry| Arc::ptr_eq(&entry.state, &self.state))
        {
            return Err(crate::Error::InvalidState(
                "Transactions must finish in reverse order of creation".into(),
            ));
        }
        Ok(stack.pop().expect("Validated transaction missing"))
    }
}

/// 미완료 가드는 락 획득 여부와 무관하게 참여한 트랜잭션을 실패로 표시합니다.
impl Drop for TxGuard {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.state.rollback_only.store(true, Ordering::Release);
        if self.stack_index.is_some() {
            self.state.abandoned.store(true, Ordering::Release);
            if let Ok(mut stack) = self.stack.try_lock()
                && stack
                    .last()
                    .is_some_and(|entry| Arc::ptr_eq(&entry.state, &self.state))
            {
                // SQLx의 Drop이 롤백을 시작합니다. 락을 못 잡으면 컨텍스트
                // 종료 시 정리합니다.
                stack.pop();
            }
        }
        warn!(
            db = self.db_name,
            tx_name = self.tx_name,
            "Unfinished transaction guard dropped"
        );
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_sample;
