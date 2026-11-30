CREATE TABLE IF NOT EXISTS conbira_app_configs (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    dek_id TEXT REFERENCES conbira_deks (id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP
);

COMMENT ON TABLE conbira_app_configs IS '애플리케이션 설정값';
COMMENT ON COLUMN conbira_app_configs.key IS '설정의 고유 키';
COMMENT ON COLUMN conbira_app_configs.value IS '평문 또는 DEK로 암호화한 설정값';
COMMENT ON COLUMN conbira_app_configs.dek_id IS '암호화에 사용한 DEK ID (평문 설정은 NULL)';
COMMENT ON COLUMN conbira_app_configs.updated_at IS '설정값 최종 변경 시각';
