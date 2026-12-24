-- 项目验证命令按修订保存，每次改动新增一行。候选分支只能改仓库内容，不能改这里的登记。
CREATE TABLE project_check(
 check_id TEXT NOT NULL, revision INTEGER NOT NULL CHECK(revision>0),
 project TEXT NOT NULL REFERENCES project(project_id),
 name TEXT NOT NULL, command TEXT NOT NULL,
 timeout INTEGER NOT NULL CHECK(timeout BETWEEN 1 AND 7200),
 output INTEGER NOT NULL CHECK(output BETWEEN 16 AND 1024),
 env TEXT NOT NULL CHECK(json_valid(env)), files TEXT NOT NULL CHECK(json_valid(files)),
 state TEXT NOT NULL CHECK(state IN ('active','removed')),
 created INTEGER NOT NULL, source TEXT NOT NULL UNIQUE REFERENCES request(receipt_id),
 PRIMARY KEY(check_id,revision)
) STRICT;
CREATE INDEX check_project ON project_check(project,check_id,revision);
CREATE TRIGGER check_kept BEFORE UPDATE ON project_check
 BEGIN SELECT RAISE(ABORT,'验证命令只能新增修订'); END;
-- 一次验证。基线、候选和原测试配置各自留下一条 check_step。
CREATE TABLE check_run(
 run_id TEXT PRIMARY KEY, project TEXT NOT NULL REFERENCES project(project_id),
 check_id TEXT NOT NULL, revision INTEGER NOT NULL,
 repo_key TEXT NOT NULL, base_ref TEXT NOT NULL, head_ref TEXT NOT NULL,
 compared INTEGER NOT NULL CHECK(compared IN (0,1)),
 process TEXT CHECK(process IS NULL OR json_valid(process)),
 result TEXT NOT NULL, detail TEXT NOT NULL CHECK(json_valid(detail)),
 created INTEGER NOT NULL, finished INTEGER,
 source TEXT NOT NULL UNIQUE REFERENCES request(receipt_id),
 CHECK((result='running')=(finished IS NULL)),
 FOREIGN KEY(check_id,revision) REFERENCES project_check(check_id,revision)
) STRICT;
CREATE INDEX check_recent ON check_run(project,created);
CREATE UNIQUE INDEX check_single ON check_run(project) WHERE result='running';
CREATE TRIGGER check_sealed BEFORE UPDATE ON check_run WHEN OLD.result<>'running'
 BEGIN SELECT RAISE(ABORT,'验证记录已封存'); END;
CREATE TABLE check_step(
 run_id TEXT NOT NULL REFERENCES check_run(run_id),
 role TEXT NOT NULL CHECK(role IN ('baseline','candidate','original')),
 commit_ref TEXT NOT NULL, status TEXT NOT NULL,
 exit_code INTEGER, signal INTEGER, elapsed INTEGER NOT NULL,
 output TEXT NOT NULL, bytes INTEGER NOT NULL, digest TEXT NOT NULL,
 truncated INTEGER NOT NULL CHECK(truncated IN (0,1)),
 failures TEXT NOT NULL CHECK(json_valid(failures)), note TEXT NOT NULL,
 PRIMARY KEY(run_id,role)
) STRICT;
CREATE TRIGGER step_kept BEFORE UPDATE ON check_step
 BEGIN SELECT RAISE(ABORT,'验证证据只能新增'); END;
