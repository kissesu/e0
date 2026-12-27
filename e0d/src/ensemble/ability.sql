CREATE TABLE IF NOT EXISTS abilities (
    id TEXT PRIMARY KEY, family TEXT NOT NULL, rev INTEGER NOT NULL, name TEXT NOT NULL,
    project_id TEXT NOT NULL, group_id TEXT NOT NULL, task_id TEXT NOT NULL REFERENCES tasks(id),
    member_id TEXT NOT NULL, origin_task TEXT NOT NULL REFERENCES tasks(id),
    artifact TEXT NOT NULL REFERENCES artifacts(id), hash TEXT NOT NULL, verification TEXT NOT NULL,
    details TEXT NOT NULL, visibility TEXT NOT NULL, created_at INTEGER NOT NULL,
    UNIQUE(family,rev)
);
CREATE TABLE IF NOT EXISTS ability_selections (
    seq INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, family TEXT NOT NULL,
    ability_id TEXT NOT NULL REFERENCES abilities(id), state TEXT NOT NULL CHECK(state IN ('active','disabled','deprecated')),
    reason TEXT NOT NULL, task_id TEXT NOT NULL, member_id TEXT NOT NULL, created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ability_latest ON ability_selections(family,seq);
CREATE TABLE IF NOT EXISTS ability_bindings (
    task_id TEXT NOT NULL REFERENCES tasks(id), default_id TEXT NOT NULL REFERENCES abilities(id),
    ability_id TEXT NOT NULL, reason TEXT NOT NULL, PRIMARY KEY(task_id,default_id)
);
CREATE INDEX IF NOT EXISTS ability_bound ON ability_bindings(ability_id,task_id);
CREATE TABLE IF NOT EXISTS ability_calls (
    id TEXT PRIMARY KEY, ability_id TEXT NOT NULL REFERENCES abilities(id), project_id TEXT NOT NULL,
    group_id TEXT NOT NULL, task_id TEXT NOT NULL, member_id TEXT NOT NULL, attempt_id TEXT NOT NULL,
    selection TEXT NOT NULL, discovery TEXT NOT NULL, command TEXT NOT NULL,
    receipt TEXT NOT NULL DEFAULT '', state TEXT NOT NULL DEFAULT 'pending', output TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL, ended_at INTEGER
);
CREATE INDEX IF NOT EXISTS ability_pending ON ability_calls(attempt_id,state);
CREATE INDEX IF NOT EXISTS ability_uses ON ability_calls(ability_id,task_id);
CREATE UNIQUE INDEX IF NOT EXISTS ability_receipts ON ability_calls(receipt) WHERE receipt<>'';
CREATE TABLE IF NOT EXISTS ability_sharing (
    seq INTEGER PRIMARY KEY, ability_id TEXT NOT NULL REFERENCES abilities(id),
    decision_id TEXT NOT NULL, event_id TEXT NOT NULL UNIQUE
);
CREATE INDEX IF NOT EXISTS ability_scope ON ability_sharing(ability_id,seq);
CREATE VIEW IF NOT EXISTS public_abilities AS
    SELECT a.id,s.decision_id FROM abilities a JOIN ability_sharing s ON s.ability_id=a.id
    JOIN decisions d ON d.id=s.decision_id AND d.project_id=a.project_id
    WHERE s.seq=(SELECT max(seq) FROM ability_sharing WHERE ability_id=a.id)
      AND d.kind='proposal' AND d.state='approved'
      AND json_extract(d.card,'$.share_ability.id')=a.id
      AND json_extract(d.card,'$.share_ability.hash')=a.hash AND a.visibility='project';
CREATE TRIGGER IF NOT EXISTS ability_permanent BEFORE UPDATE ON abilities
    BEGIN SELECT RAISE(ABORT,'能力修订只允许追加'); END;
CREATE TRIGGER IF NOT EXISTS ability_immutable BEFORE DELETE ON abilities
    BEGIN SELECT RAISE(ABORT,'能力修订不可删除'); END;
