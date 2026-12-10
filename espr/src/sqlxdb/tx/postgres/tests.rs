use super::*;

async fn database() -> Result<sqlxdb::Database<Postgres>> {
    let db = sqlxdb::Database::new(&crate::test_support::database_config(1)).await?;
    let mut conn = db.conn().await?;
    sqlx::query("CREATE TEMPORARY TABLE tx_sample (id INTEGER PRIMARY KEY)")
        .execute(conn.handle().conn())
        .await?;
    drop(conn);
    Ok(db)
}

async fn insert(id: i32) -> Result<()> {
    let mut conn = TxContext::conn().await?;
    sqlx::query("INSERT INTO tx_sample VALUES ($1)")
        .bind(id)
        .execute(conn.handle().conn())
        .await?;
    Ok(())
}

async fn rows(db: &sqlxdb::Database<Postgres>) -> Result<Vec<i32>> {
    let mut conn = db.conn().await?;
    Ok(sqlx::query_scalar("SELECT id FROM tx_sample ORDER BY id")
        .fetch_all(conn.handle().conn())
        .await?)
}

mod contract {
    use super::*;

    #[tokio::test]
    async fn with_tx_commits_and_returns_body_value() -> Result<()> {
        let db = database().await?;
        let value = db
            .with_tx(async {
                insert(1).await?;
                Result::Ok(42)
            })
            .await?;
        // 반환값을 유지하고 쓰기를 확정합니다.
        assert_eq!(value, 42);
        assert_eq!(rows(&db).await?, vec![1]);
        Ok(())
    }

    #[tokio::test]
    async fn with_tx_rolls_back_and_preserves_body_error() -> Result<()> {
        let db = database().await?;
        let result = db
            .with_tx(async {
                insert(1).await?;
                Result::<()>::Err(Error::InvalidParameter("transfer rejected".into()))
            })
            .await;
        // 본문 오류의 종류·내용을 유지하고 선행 쓰기를 취소합니다.
        assert!(
            matches!(result, Err(Error::InvalidParameter(message)) if message == "transfer rejected")
        );
        assert!(rows(&db).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn with_tx_rolls_back_remaining_database_after_commit_failure() -> Result<()> {
        let main = database().await?;
        let sub = database().await?;
        let mut conn = main.conn().await?;
        sqlx::query("ALTER TABLE tx_sample DROP CONSTRAINT tx_sample_pkey, ADD CONSTRAINT tx_sample_pkey PRIMARY KEY (id) DEFERRABLE INITIALLY DEFERRED")
            .execute(conn.handle().conn()).await?;
        drop(conn);
        let result = TxScope::new()
            .add("a_main", main.tx().await?)?
            .add("b_sub", sub.tx().await?)?
            .run(async {
                for name in ["a_main", "a_main", "b_sub"] {
                    let mut conn = TxContext::conn_for(name).await?;
                    sqlx::query("INSERT INTO tx_sample VALUES (1)")
                        .execute(&mut *conn)
                        .await?;
                }
                Result::Ok(())
            })
            .await;
        // main의 지연 제약 위반은 커밋 시 발생하고, 아직 열린 sub도 롤백합니다.
        assert!(matches!(result, Err(Error::DatabaseError(_))));
        assert!(rows(&main).await?.is_empty());
        assert!(rows(&sub).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn nested_rollback_preserves_outer_writes() -> Result<()> {
        let db = database().await?;
        let (result, mut handle) = TxScope::with_default(db.tx().await?)
            .run_with_handle(async {
                insert(1).await?;
                let result = Savepoint::run(async {
                    insert(2).await?;
                    Result::<()>::Err(Error::InvalidParameter("nested rejected".into()))
                })
                .await;
                // 본문 오류를 유지하고 바깥 작업은 계속할 수 있습니다.
                assert!(matches!(result, Err(Error::InvalidParameter(message)) if message == "nested rejected"));
                insert(3).await?;
                Result::Ok(())
            })
            .await;
        result?;
        handle.commit().await?;
        // 중첩 구간의 쓰기만 취소하고 외부 쓰기는 확정합니다.
        assert_eq!(rows(&db).await?, vec![1, 3]);
        Ok(())
    }

    #[tokio::test]
    async fn outer_rollback_undoes_released_savepoint() -> Result<()> {
        let db = database().await?;
        let (result, mut handle) = TxScope::with_default(db.tx().await?)
            .run_with_handle(async {
                Savepoint::run(insert(1)).await?;
                Result::Ok(())
            })
            .await;
        result?;
        handle.rollback().await?;
        // savepoint 해제는 독립 커밋이 아니므로 외부 롤백으로 취소됩니다.
        assert!(rows(&db).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn nested_returns_value_and_outer_commit_persists_writes() -> Result<()> {
        let db = database().await?;
        db.with_tx(async {
            let value = Savepoint::run(async {
                insert(1).await?;
                Result::Ok(42)
            })
            .await?;
            // 세이브포인트 해제 후 본문 값을 반환하고 바깥 작업을 계속합니다.
            assert_eq!(value, 42);
            insert(2).await
        })
        .await?;
        // 바깥 커밋이 중첩 구간과 이후 쓰기를 함께 확정합니다.
        assert_eq!(rows(&db).await?, vec![1, 2]);
        Ok(())
    }

    #[tokio::test]
    async fn nested_without_scope_rejects_before_running_body() {
        let mut body_ran = false;
        let result = Savepoint::run(async {
            body_ran = true;
            Result::Ok(())
        })
        .await;
        // 활성 스코프가 없으면 본문 실행 전에 상태 오류를 반환합니다.
        assert!(matches!(result, Err(Error::InvalidState(_))));
        assert!(!body_ran);
    }

    #[tokio::test]
    async fn nested_for_rolls_back_named_transaction_without_rebinding_default() -> Result<()> {
        let main = database().await?;
        let sub = database().await?;
        TxScope::new()
            .add_default(main.tx().await?)?
            .add("sub", sub.tx().await?)?
            .run(async {
                let result = Savepoint::run_for("sub", async {
                    insert(1).await?;
                    let mut conn = TxContext::conn_for("sub").await?;
                    sqlx::query("INSERT INTO tx_sample VALUES (2)")
                        .execute(&mut *conn)
                        .await?;
                    Result::<()>::Err(Error::InvalidParameter("sub rejected".into()))
                })
                .await;
                // 지정한 sub만 롤백하며 기본 연결의 이름은 바뀌지 않습니다.
                assert!(matches!(result, Err(Error::InvalidParameter(message)) if message == "sub rejected"));
                Result::Ok(())
            })
            .await?;
        assert_eq!(rows(&main).await?, vec![1]);
        assert!(rows(&sub).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn nested_sql_error_is_preserved_and_outer_transaction_recovers() -> Result<()> {
        let db = database().await?;
        db.with_tx(async {
            insert(1).await?;
            let result = Savepoint::run(insert(1)).await;
            // 중복 키 오류를 유지하고 롤백으로 PostgreSQL의 실패 상태를 해제합니다.
            assert!(matches!(result, Err(Error::DatabaseError(ref error)) if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("23505")));
            insert(3).await
        })
        .await?;
        assert_eq!(rows(&db).await?, vec![1, 3]);
        Ok(())
    }

    #[tokio::test]
    async fn nested_rollback_failure_preserves_body_error_and_blocks_outer_commit() -> Result<()> {
        let db = database().await?;
        let (result, mut handle) = TxScope::with_default(db.tx().await?)
            .run_with_handle(async {
                let mut borrowed = None;
                let result = Savepoint::run(async {
                    insert(1).await?;
                    borrowed = Some(TxContext::conn().await?);
                    Result::<()>::Err(Error::InvalidParameter("body failed".into()))
                })
                .await;
                drop(borrowed);
                // 연결 대여로 롤백이 실패해도 본문 오류를 유지합니다.
                assert!(matches!(result, Err(Error::InvalidParameter(message)) if message == "body failed"));
                Result::Ok(())
            })
            .await;
        result?;
        // 실패한 세이브포인트를 포함한 루트의 커밋을 거부하고 전체 롤백합니다.
        assert!(matches!(handle.commit().await, Err(Error::InvalidState(_))));
        assert!(rows(&db).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn nested_returning_connection_fails_and_blocks_outer_commit() -> Result<()> {
        let db = database().await?;
        let (result, mut handle) = TxScope::with_default(db.tx().await?)
            .run_with_handle(async {
                let result = Savepoint::run(async {
                    insert(1).await?;
                    TxContext::conn().await
                })
                .await;
                // 반환값이 연결을 잡고 있으면 세이브포인트 해제를 거부합니다.
                assert!(matches!(result, Err(Error::InvalidState(_))));
                Result::Ok(())
            })
            .await;
        result?;
        assert!(matches!(handle.commit().await, Err(Error::InvalidState(_))));
        assert!(rows(&db).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn cancelled_nested_blocks_outer_commit() -> Result<()> {
        let db = database().await?;
        let (result, mut handle) = TxScope::with_default(db.tx().await?)
            .run_with_handle(async {
                insert(1).await?;
                let (ready, reached) = tokio::sync::oneshot::channel();
                let mut nested = Box::pin(Savepoint::run(async {
                    insert(2).await?;
                    ready.send(()).unwrap();
                    std::future::pending::<()>().await;
                    Result::Ok(())
                }));
                tokio::select! {
                    _ = &mut nested => panic!("nested completed unexpectedly"),
                    result = reached => result.unwrap(),
                }
                drop(nested);
                // 생성과 쓰기 완료 후 취소하면 바깥 트랜잭션도 재사용할 수
                // 없습니다.
                assert!(matches!(
                    TxContext::conn().await,
                    Err(Error::InvalidState(_))
                ));
                Result::Ok(())
            })
            .await;
        result?;
        assert!(matches!(handle.commit().await, Err(Error::InvalidState(_))));
        assert!(rows(&db).await?.is_empty());
        Ok(())
    }
}

mod regression {
    use super::*;

    #[tokio::test]
    async fn dropped_nested_guard_blocks_root_commit() -> Result<()> {
        let db = database().await?;
        let (result, mut handle) = TxScope::with_default(db.tx().await?)
            .run_with_handle(async {
                let nested = Savepoint::begin().await?;
                insert(1).await?;
                drop(nested);
                Result::Ok(())
            })
            .await;
        result?;
        // 미완료 가드를 버리면 전체를 롤백하고 상태 오류를 반환합니다.
        assert!(matches!(handle.commit().await, Err(Error::InvalidState(_))));
        assert!(rows(&db).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn reentrant_borrow_and_begin_fail_without_poisoning_root() -> Result<()> {
        let db = database().await?;
        db.with_tx(async {
            let conn = TxContext::conn().await?;
            assert!(matches!(
                TxContext::conn().await,
                Err(Error::InvalidState(_))
            ));
            assert!(matches!(
                TxContext::try_conn().await,
                Err(Error::InvalidState(_))
            ));
            assert!(matches!(
                Savepoint::begin().await,
                Err(Error::InvalidState(_))
            ));
            drop(conn);
            insert(1).await
        })
        .await?;
        assert_eq!(rows(&db).await?, vec![1]);
        Ok(())
    }

    #[tokio::test]
    async fn finishing_while_borrowed_fails_and_blocks_root_commit() -> Result<()> {
        let db = database().await?;
        let (result, mut handle) = TxScope::with_default(db.tx().await?)
            .run_with_handle(async {
                let nested = Savepoint::begin().await?;
                insert(1).await?;
                let conn = TxContext::conn().await?;
                assert!(matches!(
                    nested.release().await,
                    Err(Error::InvalidState(_))
                ));
                drop(conn);
                assert!(matches!(
                    TxContext::conn().await,
                    Err(Error::InvalidState(_))
                ));
                assert!(matches!(
                    TxContext::try_conn().await,
                    Err(Error::InvalidState(_))
                ));
                Result::Ok(())
            })
            .await;
        result?;
        assert!(matches!(handle.commit().await, Err(Error::InvalidState(_))));
        assert!(rows(&db).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn out_of_order_finish_does_not_pop_another_savepoint() -> Result<()> {
        let db = database().await?;
        let (result, mut handle) = TxScope::with_default(db.tx().await?)
            .run_with_handle(async {
                let first = Savepoint::begin().await?;
                let second = Savepoint::begin().await?;
                insert(1).await?;
                assert!(matches!(first.release().await, Err(Error::InvalidState(_))));
                // 잘못된 종료가 두 번째 savepoint를 제거하지 않습니다.
                assert_eq!(second.slot.inner.lock().await.savepoints.len(), 2);
                second.rollback().await?;
                Result::Ok(())
            })
            .await;
        result?;
        assert!(matches!(handle.commit().await, Err(Error::InvalidState(_))));
        assert!(rows(&db).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn rollback_all_reports_busy_slot_and_rolls_back_other_slots() -> Result<()> {
        let main = database().await?;
        let sub = database().await?;
        let scope = TxScope::new()
            .add("main", main.tx().await?)?
            .add("sub", sub.tx().await?)?;
        let (result, mut handle) = scope
            .run_with_handle(async {
                for name in ["main", "sub"] {
                    let mut conn = TxContext::conn_for(name).await?;
                    sqlx::query("INSERT INTO tx_sample VALUES (1)")
                        .execute(&mut *conn)
                        .await?;
                }
                TxContext::conn_for("main").await
            })
            .await;
        let conn = result?;
        // 대여 중인 main을 성공으로 숨기지 않으며 sub의 롤백은 계속 시도합니다.
        assert!(matches!(
            handle.rollback_all().await,
            Err(Error::InvalidState(_))
        ));
        assert!(handle.slots["sub"].inner.lock().await.tx.is_none());
        assert!(rows(&sub).await?.is_empty());
        drop(conn);
        handle.rollback_all().await?;
        assert!(rows(&main).await?.is_empty());
        Ok(())
    }
    #[tokio::test]
    async fn commit_all_preflights_every_slot() -> Result<()> {
        for failure in ["rollback_only", "savepoint", "borrow"] {
            let main = database().await?;
            let sub = database().await?;
            let (result, mut handle) = TxScope::new()
                .add("a_main", main.tx().await?)?
                .add("b_sub", sub.tx().await?)?
                .run_with_handle(async {
                    for name in ["a_main", "b_sub"] {
                        let mut conn = TxContext::conn_for(name).await?;
                        sqlx::query("INSERT INTO tx_sample VALUES (1)")
                            .execute(conn.handle().conn())
                            .await?;
                    }
                    let guard = if failure != "borrow" {
                        Some(Savepoint::begin_for("b_sub").await?)
                    } else {
                        None
                    };
                    let conn = if failure == "borrow" {
                        Some(TxContext::conn_for("b_sub").await?)
                    } else {
                        None
                    };
                    if failure == "rollback_only" {
                        drop(guard);
                        return Result::Ok((None, conn));
                    }
                    Result::Ok((guard, conn))
                })
                .await;
            let (guard, conn) = result?;
            assert!(matches!(
                handle.commit_all().await,
                Err(Error::InvalidState(_))
            ));
            // No earlier database was committed for a locally detectable
            // failure.
            assert!(
                handle.slots["a_main"]
                    .inner
                    .try_lock()
                    .unwrap()
                    .tx
                    .is_some()
            );
            drop(guard);
            drop(conn);
            handle.rollback_all().await?;
            assert!(rows(&main).await?.is_empty());
            assert!(rows(&sub).await?.is_empty());
        }
        Ok(())
    }

    #[tokio::test]
    async fn try_conn_distinguishes_missing_closed_and_active_slots() -> Result<()> {
        assert!(TxContext::try_conn().await?.is_none());
        let db = database().await?;
        let (result, mut handle) = TxScope::with_default(db.tx().await?)
            .run_with_handle(async {
                assert!(TxContext::try_conn_for("missing").await?.is_none());
                assert!(TxContext::try_conn().await?.is_some());
                let slot = TxContext::get_active_slot(DEFAULT_TX)?;
                slot.scope_ended.store(true, Ordering::Release);
                assert!(TxContext::try_conn().await?.is_none());
                Result::Ok(())
            })
            .await;
        result?;
        handle.rollback().await?;
        Ok(())
    }

    #[tokio::test]
    async fn savepoint_rollback_recovers_after_sql_error() -> Result<()> {
        let db = database().await?;
        db.with_tx(async {
            insert(1).await?;
            let nested = Savepoint::begin().await?;
            assert!(matches!(insert(1).await, Err(Error::DatabaseError(_))));
            let error = insert(2).await.unwrap_err();
            assert!(matches!(error, Error::DatabaseError(ref error) if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("25P02")));
            nested.rollback().await?;
            insert(3).await
        }).await?;
        assert_eq!(rows(&db).await?, vec![1, 3]);
        Ok(())
    }

    #[tokio::test]
    async fn cancelled_scope_closes_and_poisons_slots() -> Result<()> {
        let db = database().await?;
        let scope = TxScope::with_default(db.tx().await?);
        let slot = scope.slots[DEFAULT_TX].clone();
        let (ready, reached) = tokio::sync::oneshot::channel();
        let mut run = Box::pin(scope.run_with_handle(async {
            insert(1).await?;
            ready.send(()).unwrap();
            std::future::pending::<()>().await;
            Result::Ok(())
        }));
        // Cancel only after the database write completed inside the scope.
        tokio::select! {
            _ = &mut run => panic!("scope completed unexpectedly"),
            result = reached => result.unwrap(),
        }
        drop(run);
        assert!(slot.scope_ended.load(Ordering::Acquire));
        assert!(slot.rollback_only.load(Ordering::Acquire));
        drop(slot);
        assert!(rows(&db).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn panicked_scope_closes_and_poisons_slots() -> Result<()> {
        let db = database().await?;
        let scope = TxScope::with_default(db.tx().await?);
        let slot = scope.slots[DEFAULT_TX].clone();
        let task = tokio::spawn(scope.run_with_handle(async {
            insert(1).await.unwrap();
            panic!("scope panic");
        }));
        assert!(matches!(task.await, Err(error) if error.is_panic()));
        assert!(slot.scope_ended.load(Ordering::Acquire));
        assert!(slot.rollback_only.load(Ordering::Acquire));
        drop(slot);
        assert!(rows(&db).await?.is_empty());
        Ok(())
    }
}
