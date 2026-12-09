mod regression {
    use super::super::*;

    fn guard(stack: Arc<Mutex<TxStack>>, state: Arc<TxState>, index: Option<usize>) -> TxGuard {
        TxGuard {
            db_name: DEFAULT_DB,
            stack_index: index,
            finished: false,
            tx_name: "regression",
            stack,
            state,
        }
    }

    async fn transaction_stack(count: usize) -> crate::Result<Arc<Mutex<TxStack>>> {
        let config = crate::test_support::database_config(count as u32);
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(config.max_connections)
            .connect(&config.url)
            .await?;
        let mut entries = Vec::new();
        for _ in 0..count {
            entries.push(TxEntry {
                tx: pool.begin().await?,
                started_at: Instant::now(),
                tx_name: "regression",
                state: Arc::new(TxState::default()),
            });
        }
        Ok(Arc::new(Mutex::new(entries)))
    }

    #[tokio::test]
    async fn participant_drop_marks_failure_while_stack_is_locked() {
        let stack = Arc::new(Mutex::new(Vec::new()));
        let state = Arc::new(TxState::default());
        let participant = guard(stack.clone(), state.clone(), None);
        let _connection = stack.lock().await;
        drop(participant);
        // 연결이 스택 락을 보유해도 참여자의 실패 표시를 잃지 않습니다.
        assert!(state.rollback_only.load(Ordering::Acquire));
        assert!(!state.abandoned.load(Ordering::Acquire));
    }

    #[tokio::test]
    async fn cancelled_commit_marks_owner_abandoned_while_waiting_for_lock() {
        let stack = Arc::new(Mutex::new(Vec::new()));
        let state = Arc::new(TxState::default());
        let owner = guard(stack.clone(), state.clone(), Some(0));
        let _connection = stack.lock().await;
        let mut commit = Box::pin(owner.commit());
        let poll =
            std::future::poll_fn(|cx| std::task::Poll::Ready(commit.as_mut().poll(cx))).await;
        assert!(poll.is_pending());
        drop(commit);
        // 커밋의 락 대기 중 취소돼도 미완료 소유자로 기록합니다.
        assert!(state.abandoned.load(Ordering::Acquire));
        assert!(state.rollback_only.load(Ordering::Acquire));
    }

    #[tokio::test]
    async fn out_of_order_commit_preserves_inner_transaction() -> crate::Result<()> {
        let stack = transaction_stack(2).await?;
        let outer_state = stack.lock().await[0].state.clone();
        let inner_state = stack.lock().await[1].state.clone();
        let outer = guard(stack.clone(), outer_state.clone(), Some(0));
        let inner = guard(stack.clone(), inner_state.clone(), Some(1));

        let result = outer.commit().await;
        // 외부 가드를 먼저 커밋해도 내부 트랜잭션을 꺼내거나 확정하지 않습니다.
        assert!(matches!(result, Err(crate::Error::InvalidState(_))));
        assert_eq!(stack.lock().await.len(), 2);
        assert!(Arc::ptr_eq(&stack.lock().await[1].state, &inner_state));
        assert!(outer_state.abandoned.load(Ordering::Acquire));
        inner.rollback().await?;
        Ok(())
    }

    #[tokio::test]
    async fn same_depth_with_different_transaction_rejects_commit() -> crate::Result<()> {
        let stack = transaction_stack(1).await?;
        let actual_state = stack.lock().await[0].state.clone();
        let stale = guard(stack.clone(), Arc::new(TxState::default()), Some(0));
        let result = stale.commit().await;
        // 깊이가 같아도 다른 트랜잭션을 가리키는 가드는 항목을 꺼내지 못합니다.
        assert!(matches!(result, Err(crate::Error::InvalidState(_))));
        assert_eq!(stack.lock().await.len(), 1);
        assert!(Arc::ptr_eq(&stack.lock().await[0].state, &actual_state));
        guard(stack, actual_state, Some(0)).rollback().await?;
        Ok(())
    }

    #[tokio::test]
    async fn out_of_order_rollback_preserves_inner_transaction() -> crate::Result<()> {
        let stack = transaction_stack(2).await?;
        let outer_state = stack.lock().await[0].state.clone();
        let inner_state = stack.lock().await[1].state.clone();
        let result = guard(stack.clone(), outer_state, Some(0)).rollback().await;
        // 외부 가드를 먼저 롤백해도 내부 트랜잭션을 대신 꺼내지 않습니다.
        assert!(matches!(result, Err(crate::Error::InvalidState(_))));
        assert_eq!(stack.lock().await.len(), 2);
        assert!(Arc::ptr_eq(&stack.lock().await[1].state, &inner_state));
        guard(stack, inner_state, Some(1)).rollback().await?;
        Ok(())
    }

    #[tokio::test]
    async fn dropped_owner_blocks_connection_and_transaction_reuse() -> crate::Result<()> {
        let stack = transaction_stack(1).await?;
        let state = stack.lock().await[0].state.clone();
        let owner = guard(stack.clone(), state, Some(0));
        let connection = stack.clone().lock_owned().await;
        drop(owner);
        drop(connection);

        let mut context = HashMap::new();
        context.insert(DEFAULT_DB.to_string(), stack);
        DB_CONTEXT
            .scope(Arc::new(Mutex::new(context)), async {
                // Drop에서 정리 락을 못 잡은 트랜잭션을 새 호출이 재사용하지
                // 않습니다.
                assert!(matches!(
                    DbManager::conn().await,
                    Err(crate::Error::InvalidState(_))
                ));
                assert!(matches!(
                    TxGuard::begin().await,
                    Err(crate::Error::InvalidState(_))
                ));
            })
            .await;
        Ok(())
    }

    #[tokio::test]
    async fn participant_rollback_marks_original_transaction_under_requires_new()
    -> crate::Result<()> {
        let stack = transaction_stack(2).await?;
        let outer_state = stack.lock().await[0].state.clone();
        let inner_state = stack.lock().await[1].state.clone();
        guard(stack.clone(), outer_state.clone(), None)
            .rollback()
            .await?;
        // 독립 트랜잭션이 최상단이어도 참여했던 외부 트랜잭션만 실패로
        // 표시합니다.
        assert!(outer_state.rollback_only.load(Ordering::Acquire));
        assert!(!inner_state.rollback_only.load(Ordering::Acquire));
        guard(stack.clone(), inner_state, Some(1)).commit().await?;
        assert!(guard(stack, outer_state, Some(0)).commit().await.is_err());
        Ok(())
    }
}
