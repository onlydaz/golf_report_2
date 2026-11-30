-- Preserve existing credentials while moving the former Operator privileges to Leader.
ALTER TABLE users DROP CONSTRAINT users_role_check;
ALTER TABLE users DROP CONSTRAINT users_admin_identity;
ALTER TABLE users DISABLE TRIGGER users_protect_identity;
UPDATE users SET role = 'LEADER' WHERE role = 'OPERATOR';
ALTER TABLE users ENABLE TRIGGER users_protect_identity;
ALTER TABLE users ADD CONSTRAINT users_role_check CHECK (role IN ('ADMIN', 'LEADER'));
ALTER TABLE users ADD CONSTRAINT users_admin_identity CHECK (
    (role = 'ADMIN' AND username = 'admin' AND is_active)
    OR (role = 'LEADER' AND lower(username) <> 'admin')
);
