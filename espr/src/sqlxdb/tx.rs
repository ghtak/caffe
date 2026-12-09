//! Task-local transactions for controlled application environments.
//!
//! This API deliberately trades some compile-time enforcement of transaction
//! dependencies for layer separation and productivity. Runtime state checks and
//! rollback safeguards support this trade-off, but do not replace architectural
//! discipline. Applications adopting it must enforce these rules:
//! - Use one top-level with_tx entry point per transaction flow.
//! - Borrow connections only in repositories and release them immediately after
//!   each repository operation; never retain a borrow across service calls.
//! - Propagate SQL errors to with_tx, or recover with an explicit savepoint
//!   rollback before continuing. Do not consume SQL errors and return success.
//!   Commit delegates to SQLx without an additional transaction health query;
//!   an aborted PostgreSQL transaction can therefore roll back despite Ok(()).
//! - Do not use try_conn to fall back to non-transactional database access.
//! - Do not use spawn or join! within the transaction scope; execute work
//!   sequentially in the owning task.
//!
//! Explicit sqlxdb::Handle passing remains an alternative when transaction
//! dependencies must be visible in function signatures.

pub mod postgres;
