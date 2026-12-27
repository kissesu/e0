-- 帖子保留原作者、原始来源与可见范围。状态、接手关系和投递进度单独记录。
CREATE TABLE IF NOT EXISTS board_posts (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    group_id TEXT NOT NULL,
    member_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    type TEXT NOT NULL CHECK(type IN ('discovery','help','work','result')),
    text TEXT NOT NULL,
    groups TEXT NOT NULL,
    refs TEXT NOT NULL,
    root_post TEXT NOT NULL,
    source_id TEXT NOT NULL,
    reply_to TEXT NOT NULL DEFAULT '',
    corrects TEXT NOT NULL DEFAULT '',
    public_task TEXT NOT NULL DEFAULT '',
    artifact TEXT NOT NULL DEFAULT '',
    verification TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS board_project ON board_posts(project_id,type,created_at);
CREATE INDEX IF NOT EXISTS board_thread ON board_posts(root_post,created_at);
CREATE TRIGGER IF NOT EXISTS board_post_immutable BEFORE UPDATE ON board_posts
    BEGIN SELECT RAISE(ABORT,'更正请另发新帖'); END;
CREATE TRIGGER IF NOT EXISTS board_post_permanent BEFORE DELETE ON board_posts
    BEGIN SELECT RAISE(ABORT,'帖子只允许追加'); END;
CREATE TABLE IF NOT EXISTS board_public (
    public_task TEXT PRIMARY KEY REFERENCES tasks(id),
    post_id TEXT NOT NULL UNIQUE REFERENCES board_posts(id),
    rev INTEGER NOT NULL DEFAULT 1,
    min_rev INTEGER NOT NULL DEFAULT 1,
    state TEXT NOT NULL DEFAULT 'pending' CHECK(state IN ('pending','claimed','result','verified'))
);
CREATE TABLE IF NOT EXISTS board_claims (
    id TEXT PRIMARY KEY,
    public_task TEXT NOT NULL REFERENCES board_public(public_task),
    task_id TEXT NOT NULL UNIQUE REFERENCES tasks(id),
    group_id TEXT NOT NULL,
    member_id TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS board_owners ON board_claims(public_task,active,group_id);
CREATE INDEX IF NOT EXISTS board_participants ON board_claims(group_id,active);
-- 接手登记彼此不排他。只有目标改变后，旧的领取依据才整体失效。
CREATE TRIGGER IF NOT EXISTS board_goal_revision AFTER UPDATE OF goal_rev ON tasks
    WHEN NEW.public=1 AND NEW.goal_rev<>OLD.goal_rev
    BEGIN
        UPDATE board_public SET rev=rev+1,min_rev=rev+1,
            state=CASE WHEN EXISTS(SELECT 1 FROM board_claims WHERE public_task=NEW.id AND active=1)
                THEN 'claimed' ELSE 'pending' END
        WHERE public_task=NEW.id;
    END;

-- 直接消息存正文，帖子只投递引用。真正取用摘要前再次核对项目和可见范围。
CREATE TABLE IF NOT EXISTS group_messages (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    from_group TEXT NOT NULL,
    to_group TEXT NOT NULL,
    member_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    text TEXT NOT NULL DEFAULT '',
    reply_to TEXT NOT NULL DEFAULT '',
    post_id TEXT NOT NULL DEFAULT '',
    target_job TEXT NOT NULL DEFAULT '',
    read_by TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS group_inbox ON group_messages(target_job);
CREATE TABLE IF NOT EXISTS project_memory (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    group_id TEXT NOT NULL,
    member_id TEXT NOT NULL,
    task_id TEXT NOT NULL,
    topic TEXT NOT NULL,
    text TEXT NOT NULL,
    scope TEXT NOT NULL,
    groups TEXT NOT NULL,
    verification TEXT NOT NULL,
    verdict TEXT NOT NULL,
    evidence TEXT NOT NULL,
    supersedes TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS memory_history ON project_memory(project_id,topic,created_at);
CREATE INDEX IF NOT EXISTS memory_revisions ON project_memory(supersedes) WHERE supersedes<>'';

-- 先记待对账再授权执行。尝试、请求号和接手群均不构成外部效果的唯一键。
CREATE TABLE IF NOT EXISTS effect_intents (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    public_task TEXT NOT NULL REFERENCES board_public(public_task),
    purpose TEXT NOT NULL,
    task_id TEXT NOT NULL,
    group_id TEXT NOT NULL,
    member_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    claim_event TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('unknown','applied','not_applied')),
    receipt TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL,
    UNIQUE(project_id,public_task,purpose)
);
CREATE TABLE IF NOT EXISTS effect_receipts (
    receipt TEXT PRIMARY KEY REFERENCES events(id),
    intent TEXT NOT NULL REFERENCES effect_intents(id)
);
