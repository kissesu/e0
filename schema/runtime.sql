-- 仅用于新的预览实例。事件正文与任务事实在同一事务提交。
CREATE TABLE activity(
 project TEXT NOT NULL REFERENCES project(project_id), seq INTEGER NOT NULL,
 kind TEXT NOT NULL, subject TEXT NOT NULL, summary TEXT NOT NULL, created INTEGER NOT NULL,
 PRIMARY KEY(project,seq)
) STRICT;
CREATE TABLE preferences(
 memory_id TEXT PRIMARY KEY, project TEXT NOT NULL REFERENCES project(project_id),
 content TEXT NOT NULL, created INTEGER NOT NULL
) STRICT;
CREATE TABLE progress(
 task_id TEXT PRIMARY KEY, project TEXT NOT NULL, stage TEXT NOT NULL, detail TEXT NOT NULL,
 changed INTEGER NOT NULL, FOREIGN KEY(project,task_id) REFERENCES task
) STRICT;
CREATE TABLE proposal_state(
 proposal_id TEXT PRIMARY KEY REFERENCES proposal, title TEXT NOT NULL, state TEXT NOT NULL CHECK(state IN ('open','accepted','dismissed'))
) STRICT;
CREATE TABLE project_goal(
 project TEXT NOT NULL, goal_id TEXT NOT NULL, revision INTEGER NOT NULL, label TEXT NOT NULL, fixture TEXT CHECK(fixture IS NULL OR json_valid(fixture)),
 PRIMARY KEY(project,goal_id), FOREIGN KEY(project,goal_id,revision) REFERENCES goal
) STRICT;
CREATE TABLE operation(
 attempt_id TEXT PRIMARY KEY REFERENCES attempt, project TEXT NOT NULL, task TEXT NOT NULL,
 candidate TEXT UNIQUE, stage TEXT NOT NULL, result TEXT, protected INTEGER NOT NULL,
 FOREIGN KEY(project,task) REFERENCES task
) STRICT;
CREATE TABLE note(
 note_id TEXT PRIMARY KEY, project TEXT NOT NULL REFERENCES project(project_id),
 content TEXT NOT NULL, created INTEGER NOT NULL
) STRICT;
CREATE TABLE profile(
 project TEXT PRIMARY KEY REFERENCES project(project_id),
 provider TEXT CHECK(provider IN ('codex','claude')), model TEXT,
 revision INTEGER NOT NULL CHECK(revision>0), CHECK((provider IS NULL)=(model IS NULL))
) STRICT;
PRAGMA user_version=2;
CREATE TABLE exercise(
 task_id TEXT PRIMARY KEY, project TEXT NOT NULL,
 protected INTEGER NOT NULL CHECK(protected IN(0,1)),
 FOREIGN KEY(project,task_id) REFERENCES task
) STRICT;
CREATE TABLE analysis_run(
 id TEXT PRIMARY KEY REFERENCES turn(turn_id), project TEXT NOT NULL, task_id TEXT NOT NULL,
 question TEXT NOT NULL, answer TEXT NOT NULL DEFAULT '', status TEXT NOT NULL,
 created INTEGER NOT NULL, revision INTEGER NOT NULL,
 FOREIGN KEY(project,task_id,revision) REFERENCES revision
) STRICT;
CREATE INDEX queued_analysis ON analysis_run(status,created);
