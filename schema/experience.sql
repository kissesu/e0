-- 仅存来源引用，不复制讨论正文。每项拆合独立提交，后续修改保留前驱。
CREATE TABLE IF NOT EXISTS lesson(
 id TEXT PRIMARY KEY, project TEXT NOT NULL, source TEXT NOT NULL, revision INTEGER NOT NULL CHECK(revision=1),
 access TEXT NOT NULL, policy INTEGER NOT NULL, verified INTEGER,
 UNIQUE(project,source), FOREIGN KEY(project,source,revision) REFERENCES memory_source(scope,source_id,source_rev)
) STRICT;
CREATE TABLE IF NOT EXISTS lesson_move(
 id TEXT PRIMARY KEY, lesson TEXT NOT NULL REFERENCES lesson(id), previous TEXT NOT NULL,
 origin TEXT NOT NULL REFERENCES bot_context(bot_ctl_ref),
 destination TEXT NOT NULL REFERENCES bot_context(bot_ctl_ref)
) STRICT;
CREATE INDEX IF NOT EXISTS lesson_history ON lesson_move(lesson);
CREATE TABLE IF NOT EXISTS lesson_export(
 id TEXT PRIMARY KEY, lesson TEXT NOT NULL REFERENCES lesson(id), target TEXT NOT NULL REFERENCES project(project_id),
 access TEXT NOT NULL, policy INTEGER NOT NULL, method TEXT NOT NULL, expires INTEGER NOT NULL, head TEXT NOT NULL, moves INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS lesson_schedule(
 project TEXT PRIMARY KEY REFERENCES project(project_id), access TEXT NOT NULL, policy INTEGER NOT NULL
) STRICT;
CREATE VIEW IF NOT EXISTS live_lesson AS
 SELECT l.*, n.content,s.digest,
 (SELECT m.id FROM lesson_move m WHERE m.lesson=l.id AND NOT EXISTS
 (SELECT 1 FROM [forget] f WHERE f.scope=l.project AND f.target_kind='source' AND f.target_ref='lesson:'||m.id)
 ORDER BY m.rowid DESC LIMIT 1) AS head
 FROM lesson l JOIN readable_project g ON g.project_id=l.project AND g.nonce=l.access
 JOIN readable_partition k ON k.scope=l.project AND k.policy_rev=l.policy
 JOIN current_source s ON s.scope=l.project AND s.source_id=l.source AND s.source_rev=l.revision
 JOIN note n ON n.project=l.project AND n.note_id=l.source
 WHERE s.kind='note' AND s.author_kind='owner' AND s.actor_id='local' AND s.proof='explicit'
 AND s.visibility='private' AND s.target_ref=l.source AND NOT EXISTS
 (SELECT 1 FROM [forget] f WHERE f.scope=l.project AND f.target_kind='source' AND f.target_ref='lesson:'||l.id);

CREATE VIEW IF NOT EXISTS live_move AS
 SELECT m.id, a.project_id, b.bot_id, b.bot_ctl_ref
 FROM lesson_move m JOIN live_bot_context a ON a.bot_ctl_ref=m.origin
 JOIN live_bot_context b ON b.bot_ctl_ref=m.destination AND b.project_id=a.project_id
 WHERE NOT EXISTS (SELECT 1 FROM [forget] f WHERE f.scope=a.project_id AND
 f.target_ref IN ('context:'||m.origin,'context:'||m.destination));
