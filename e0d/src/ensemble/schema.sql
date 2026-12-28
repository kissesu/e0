CREATE TABLE IF NOT EXISTS groups (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    goal_id TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'work' CHECK(kind IN ('core','work','service')),
    creator TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('active','paused','released')),
    temporary INTEGER NOT NULL DEFAULT 0,
    mission TEXT NOT NULL,
    exit_when TEXT NOT NULL DEFAULT '',
    scope TEXT NOT NULL DEFAULT '{}',
    workspace TEXT NOT NULL,
    rev INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    CHECK (id <> 'core' OR (creator='human' AND goal_id='' AND temporary=0))
);
CREATE TRIGGER IF NOT EXISTS group_kind_insert BEFORE INSERT ON groups
    WHEN (NEW.id='core')<>(NEW.kind='core') OR (NEW.kind='work')<>(NEW.goal_id<>'')
    BEGIN SELECT RAISE(ABORT,'群类型和目标归属不符'); END;
CREATE TRIGGER IF NOT EXISTS group_kind_update BEFORE UPDATE OF id,kind,goal_id ON groups
    WHEN NEW.id<>OLD.id OR NEW.kind<>OLD.kind OR NEW.goal_id<>OLD.goal_id
    BEGIN SELECT RAISE(ABORT,'不能更换群身份、类型或目标'); END;
CREATE TABLE IF NOT EXISTS members (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES groups(id),
    role TEXT NOT NULL CHECK(role IN ('co','re','en','ve','ch')),
    name TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('active','paused','disabled')),
    checks TEXT NOT NULL DEFAULT '',
    rev INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    CHECK ((role='ch') = (checks<>''))
);
CREATE INDEX IF NOT EXISTS group_members ON members(group_id,role,status);
CREATE UNIQUE INDEX IF NOT EXISTS checker_of ON members(group_id,checks)
    WHERE role='ch' AND status<>'disabled';

-- 配置按内容复用。任务只持有群级和成员级的修订引用，模型不能按任意修订号取正文。
CREATE TABLE IF NOT EXISTS config_revisions (
    rev TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS config_drafts (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL,
    member_id TEXT NOT NULL,
    base_rev TEXT NOT NULL,
    actual_rev TEXT NOT NULL,
    text TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS config_snapshots (
    snapshot TEXT NOT NULL,
    group_id TEXT NOT NULL,
    member_id TEXT NOT NULL,
    rev TEXT NOT NULL,
    error TEXT NOT NULL DEFAULT '',
    PRIMARY KEY(snapshot,group_id,member_id)
);
CREATE TABLE IF NOT EXISTS handoffs (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    goal_id TEXT NOT NULL,
    sender TEXT NOT NULL,
    recipient TEXT NOT NULL,
    text TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    source_job TEXT NOT NULL,
    target_job TEXT NOT NULL DEFAULT '',
    materials TEXT NOT NULL DEFAULT '[]',
    artifact TEXT NOT NULL DEFAULT '',
    read_by TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS handoff_inbox ON handoffs(recipient,read_by,created_at);
CREATE INDEX IF NOT EXISTS handoff_target ON handoffs(target_job) WHERE target_job<>'';
CREATE INDEX IF NOT EXISTS handoff_source ON handoffs(source_job,kind);
CREATE TABLE IF NOT EXISTS member_calls (
    job_id TEXT NOT NULL,
    call_id TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    response TEXT NOT NULL,
    PRIMARY KEY(job_id,call_id)
);
CREATE TABLE IF NOT EXISTS member_receipts (
    job_id TEXT PRIMARY KEY,
    publish INTEGER NOT NULL
);

-- 创建关系永久保留。长期群的托管方可在创建群解散后改变。
CREATE TABLE IF NOT EXISTS group_lifecycle (
    group_id TEXT PRIMARY KEY REFERENCES groups(id),
    stage TEXT NOT NULL CHECK(stage IN ('preparing','ready','closing','releasing','released')),
    task_id TEXT NOT NULL,
    author_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    work_scope TEXT NOT NULL,
    steward TEXT NOT NULL,
    retention TEXT NOT NULL DEFAULT '[]',
    close_requested INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS lifecycle_stage ON group_lifecycle(stage,steward);

-- 委派收件与真正接手分开。回传复用根任务上的等待项，不占用模型回合。
CREATE TABLE IF NOT EXISTS group_delegations (
    id TEXT PRIMARY KEY,
    goal_id TEXT NOT NULL,
    source_task TEXT NOT NULL REFERENCES tasks(id),
    target_task TEXT NOT NULL REFERENCES tasks(id),
    from_group TEXT NOT NULL,
    to_group TEXT NOT NULL,
    sender TEXT NOT NULL,
    recipient TEXT NOT NULL,
    mode TEXT NOT NULL CHECK(mode IN ('delegate','transfer','split','merge')),
    state TEXT NOT NULL,
    rev INTEGER NOT NULL DEFAULT 1,
    source_rev INTEGER NOT NULL,
    text TEXT NOT NULL,
    materials TEXT NOT NULL DEFAULT '[]',
    dependencies TEXT NOT NULL DEFAULT '[]',
    artifacts TEXT NOT NULL DEFAULT '[]',
    source_job TEXT NOT NULL,
    target_job TEXT NOT NULL,
    return_job TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    returned_at INTEGER
);
CREATE INDEX IF NOT EXISTS delegation_inbox ON group_delegations(target_task,to_group);
CREATE INDEX IF NOT EXISTS delegation_outbox ON group_delegations(source_task,from_group);
CREATE INDEX IF NOT EXISTS delegation_pending ON group_delegations(target_task) WHERE returned_at IS NULL;
