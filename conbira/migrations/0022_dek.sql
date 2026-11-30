-- KEK로 암호화한 DEK만 저장한다.
CREATE TABLE IF NOT EXISTS conbira_deks (
    id TEXT PRIMARY KEY,
    wrapped_dek TEXT NOT NULL,
    description TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP
);

COMMENT ON TABLE conbira_deks IS 'KEK로 암호화한 데이터 암호화 키';
COMMENT ON COLUMN conbira_deks.id IS '데이터 암호화 키의 고유 식별자';
COMMENT ON COLUMN conbira_deks.wrapped_dek IS '키 제공자 형식으로 암호화한 DEK';
COMMENT ON COLUMN conbira_deks.description IS 'DEK 용도에 대한 설명';
COMMENT ON COLUMN conbira_deks.created_at IS 'DEK 생성 시각';
