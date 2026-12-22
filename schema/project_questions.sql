-- 项目提问不生成任务。任务分析继续绑定原修订，旧问题及其排队顺序原样保留。
CREATE TABLE project_analysis(
 id TEXT PRIMARY KEY REFERENCES turn(turn_id), project TEXT NOT NULL REFERENCES project(project_id), task_id TEXT,
 question TEXT NOT NULL, answer TEXT NOT NULL DEFAULT '', status TEXT NOT NULL,
 created INTEGER NOT NULL, revision INTEGER NOT NULL,
 CHECK ((task_id IS NULL AND revision=0) OR (task_id IS NOT NULL AND revision>0)),
 FOREIGN KEY(project,task_id,revision) REFERENCES revision
) STRICT;
INSERT INTO project_analysis SELECT * FROM analysis_run ORDER BY rowid;
DROP TABLE analysis_run;
ALTER TABLE project_analysis RENAME TO analysis_run;
CREATE INDEX queued_analysis ON analysis_run(status,created);
