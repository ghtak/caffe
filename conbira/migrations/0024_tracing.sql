INSERT INTO conbira_rbac_permissions (code, name, description)
VALUES
    ('tracing.filter.manage', '트레이싱 필터 관리', '콘솔과 파일 로그 필터를 즉시 변경')
ON CONFLICT (code) DO NOTHING;

INSERT INTO conbira_rbac_role_permissions (role_id, permission_id)
SELECT r.id, p.id
FROM conbira_rbac_roles r
JOIN conbira_rbac_permissions p ON p.code = 'tracing.filter.manage'
WHERE r.code = 'admin'
ON CONFLICT (role_id, permission_id) DO NOTHING;