CREATE TABLE IF NOT EXISTS settings(
 id INTEGER PRIMARY KEY CHECK(id=1),dataset TEXT NOT NULL,provider TEXT NOT NULL DEFAULT 'codex',
 model TEXT NOT NULL DEFAULT '',effort TEXT NOT NULL DEFAULT 'low',model_rev INTEGER NOT NULL DEFAULT 1,
 default_grant TEXT NOT NULL DEFAULT '{"roots":[]}',default_rev INTEGER NOT NULL DEFAULT 1,
 follows_paused INTEGER NOT NULL DEFAULT 0,generation INTEGER NOT NULL DEFAULT 0,imported TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS human_profile(
 id INTEGER PRIMARY KEY CHECK(id=1), name TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS client_checks(
 provider TEXT PRIMARY KEY CHECK(provider IN ('codex','claude')),summary TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS requests(
 id TEXT PRIMARY KEY,hash TEXT NOT NULL,response TEXT NOT NULL,at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS goals(
 id TEXT PRIMARY KEY,name TEXT NOT NULL,coordinator TEXT NOT NULL DEFAULT 'co-1',state TEXT NOT NULL DEFAULT 'active',rev INTEGER NOT NULL DEFAULT 1,
 goal TEXT NOT NULL,goal_rev INTEGER NOT NULL DEFAULT 1,grant_json TEXT NOT NULL,
 origin_id TEXT NOT NULL,intent TEXT NOT NULL DEFAULT '',created_at INTEGER NOT NULL,updated_at INTEGER NOT NULL,
 progress TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS revisions(
 seq INTEGER PRIMARY KEY,goal_id TEXT NOT NULL,kind TEXT NOT NULL,rev INTEGER NOT NULL,
 text TEXT NOT NULL,created_at INTEGER NOT NULL,message_id TEXT NOT NULL DEFAULT '',member_id TEXT NOT NULL DEFAULT '',
 previous INTEGER,withdrawn INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS decisions(
 id TEXT PRIMARY KEY,goal_id TEXT NOT NULL,task_id TEXT NOT NULL,message_id TEXT NOT NULL,
 kind TEXT NOT NULL,rev INTEGER NOT NULL DEFAULT 1,state TEXT NOT NULL DEFAULT 'pending',card TEXT NOT NULL,
 answer TEXT NOT NULL DEFAULT '',created_at INTEGER NOT NULL,goal_rev INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS messages(
 seq INTEGER PRIMARY KEY,id TEXT NOT NULL UNIQUE,at INTEGER NOT NULL,goal_id TEXT NOT NULL DEFAULT '',
 task_id TEXT NOT NULL DEFAULT '',group_id TEXT NOT NULL DEFAULT 'core',member_id TEXT NOT NULL DEFAULT '',
 role TEXT NOT NULL,text TEXT NOT NULL,kind TEXT NOT NULL,reply_to TEXT NOT NULL DEFAULT '',
 card TEXT NOT NULL DEFAULT '{}',reference TEXT NOT NULL DEFAULT '',intent TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS conversation ON messages(goal_id,seq);
CREATE INDEX IF NOT EXISTS messages_task ON messages(task_id);
CREATE INDEX IF NOT EXISTS corrected_reply ON messages(reply_to,goal_id,seq)
 WHERE role='human' AND group_id='core' AND intent='team_error';
CREATE TABLE IF NOT EXISTS message_links(
 message_id TEXT NOT NULL REFERENCES messages(id),position INTEGER NOT NULL,
 object_id TEXT NOT NULL,kind TEXT NOT NULL,details TEXT NOT NULL,
 PRIMARY KEY(message_id,position),UNIQUE(message_id,object_id)
);
CREATE INDEX IF NOT EXISTS event_links ON message_links(object_id,message_id);
CREATE TABLE IF NOT EXISTS media(
 id TEXT PRIMARY KEY,name TEXT NOT NULL,type TEXT NOT NULL,size INTEGER NOT NULL,hash TEXT NOT NULL,
 data BLOB NOT NULL,message_id TEXT NOT NULL DEFAULT '',created_at INTEGER NOT NULL,position INTEGER NOT NULL DEFAULT 0,
 status TEXT NOT NULL DEFAULT '已保存'
);
CREATE INDEX IF NOT EXISTS attachments ON media(message_id,position);
CREATE TABLE IF NOT EXISTS media_results(
 receipt TEXT PRIMARY KEY,media_id TEXT NOT NULL REFERENCES media(id),attempt_id TEXT NOT NULL,
 member_id TEXT NOT NULL,created_at INTEGER NOT NULL,result TEXT NOT NULL,UNIQUE(media_id,attempt_id)
);
-- 只有桌面上传、尚未随消息提交的原件才有窗口归属。
CREATE TABLE IF NOT EXISTS media_uploads(
 id TEXT PRIMARY KEY REFERENCES media(id) ON DELETE CASCADE, window_id TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS media_attached AFTER UPDATE OF message_id ON media
 WHEN new.message_id<>'' BEGIN DELETE FROM media_uploads WHERE id=new.id; END;
CREATE TABLE IF NOT EXISTS tasks(
 id TEXT PRIMARY KEY,flow_id TEXT NOT NULL,goal_id TEXT NOT NULL,group_id TEXT NOT NULL,
 member_id TEXT NOT NULL,source TEXT NOT NULL,parent_id TEXT NOT NULL DEFAULT '',title TEXT NOT NULL,
 state TEXT NOT NULL DEFAULT 'queued',rev INTEGER NOT NULL DEFAULT 1,goal_rev INTEGER NOT NULL DEFAULT 0,
 created_at INTEGER NOT NULL,updated_at INTEGER NOT NULL,origin TEXT NOT NULL,snapshot TEXT NOT NULL,
 progress TEXT NOT NULL DEFAULT '',build TEXT NOT NULL DEFAULT '',provider TEXT NOT NULL DEFAULT '',
 model TEXT NOT NULL DEFAULT '',effort TEXT NOT NULL DEFAULT '',model_rev INTEGER NOT NULL DEFAULT 0,
 public INTEGER NOT NULL DEFAULT 0,post_id TEXT NOT NULL DEFAULT '',delivery TEXT NOT NULL DEFAULT '',
 follow_id TEXT NOT NULL DEFAULT '',follow_rev INTEGER NOT NULL DEFAULT 0,dependencies TEXT NOT NULL DEFAULT '[]',
 resume_at INTEGER,worktree TEXT NOT NULL DEFAULT '',cleaned INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS task_flow ON tasks(flow_id);
CREATE INDEX IF NOT EXISTS task_parent ON tasks(parent_id);
CREATE INDEX IF NOT EXISTS task_goal ON tasks(goal_id,state);
CREATE UNIQUE INDEX IF NOT EXISTS commitment_task ON tasks(follow_id) WHERE origin='commitment';
CREATE TABLE IF NOT EXISTS jobs(
 id TEXT PRIMARY KEY,task_id TEXT NOT NULL REFERENCES tasks(id),member_id TEXT NOT NULL,kind TEXT NOT NULL,
 prompt TEXT NOT NULL,state TEXT NOT NULL DEFAULT 'queued',rev INTEGER NOT NULL,created_at INTEGER NOT NULL,
 attempt_id TEXT NOT NULL DEFAULT '',grants TEXT NOT NULL DEFAULT '{}',result TEXT NOT NULL DEFAULT '',
 retry_at INTEGER,run_after TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS job_queue ON jobs(state,created_at);
CREATE INDEX IF NOT EXISTS job_task ON jobs(task_id,state);
CREATE TABLE IF NOT EXISTS attempts(
 id TEXT PRIMARY KEY,job_id TEXT NOT NULL,task_id TEXT NOT NULL,member_id TEXT NOT NULL,rev INTEGER NOT NULL,
 created_at INTEGER NOT NULL,state TEXT NOT NULL,provider TEXT NOT NULL,model TEXT NOT NULL,effort TEXT NOT NULL,
 session_id TEXT NOT NULL DEFAULT '',turn_id TEXT NOT NULL DEFAULT '',output TEXT NOT NULL DEFAULT '',
 usage TEXT NOT NULL DEFAULT '{}',ended_at INTEGER,build TEXT NOT NULL,identity TEXT NOT NULL DEFAULT '',
 session_goal TEXT NOT NULL DEFAULT '', prior TEXT NOT NULL DEFAULT '',ephemeral INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS attempt_job ON attempts(job_id);
CREATE INDEX IF NOT EXISTS merge_stages ON events(kind,seq) WHERE kind IN ('merge.batch','merge.progress');
CREATE INDEX IF NOT EXISTS work_batch ON events(at) WHERE kind IN ('merge.suite','merge.suite_reused','merge.packaged');
CREATE TABLE IF NOT EXISTS sessions(
 member_id TEXT NOT NULL,provider TEXT NOT NULL,session_id TEXT NOT NULL,identity TEXT NOT NULL,
 goal_id TEXT NOT NULL DEFAULT '',compact INTEGER NOT NULL DEFAULT 0,updated_at INTEGER NOT NULL,PRIMARY KEY(member_id,provider,goal_id)
);
CREATE TABLE IF NOT EXISTS commitments(
 id TEXT PRIMARY KEY,goal_id TEXT NOT NULL,task_id TEXT NOT NULL,member_id TEXT NOT NULL,
 text TEXT NOT NULL,due_at INTEGER NOT NULL,state TEXT NOT NULL DEFAULT 'open',created_at INTEGER NOT NULL,closed_at INTEGER
);
CREATE INDEX IF NOT EXISTS commitment_queue ON commitments(due_at) WHERE state='open';
CREATE TABLE IF NOT EXISTS follows(
 id TEXT PRIMARY KEY,goal_id TEXT NOT NULL,kind TEXT NOT NULL,text TEXT NOT NULL,state TEXT NOT NULL DEFAULT 'active',
 rev INTEGER NOT NULL DEFAULT 1,due_at INTEGER,period INTEGER NOT NULL DEFAULT 0,clock TEXT NOT NULL DEFAULT '',
 path TEXT NOT NULL DEFAULT '',baseline TEXT NOT NULL DEFAULT '',checked_at INTEGER,error TEXT NOT NULL DEFAULT '',
 provider TEXT NOT NULL,source TEXT NOT NULL DEFAULT '',pending TEXT NOT NULL DEFAULT '',observed TEXT NOT NULL DEFAULT '',
 created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS follow_queue ON follows(state,kind,due_at);
CREATE TABLE IF NOT EXISTS artifacts(
 id TEXT PRIMARY KEY,goal_id TEXT NOT NULL,task_id TEXT NOT NULL,member_id TEXT NOT NULL,name TEXT NOT NULL,
 path TEXT NOT NULL,hash TEXT NOT NULL,created_at INTEGER NOT NULL,status TEXT NOT NULL,evidence TEXT NOT NULL DEFAULT '',
 message_id TEXT NOT NULL DEFAULT '',supersedes TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS task_flow ON tasks(flow_id);
CREATE TABLE IF NOT EXISTS outbox(
 id TEXT PRIMARY KEY,at INTEGER NOT NULL,message_id TEXT NOT NULL,kind TEXT NOT NULL,receiver TEXT NOT NULL,
 intent TEXT NOT NULL UNIQUE,state TEXT NOT NULL,receipt TEXT NOT NULL DEFAULT ''
);


-- 已完成盲评的独立报告。实验材料、未公开题库及账号不进入业务数据库。
CREATE TABLE IF NOT EXISTS research_reports(
 study_id TEXT PRIMARY KEY, name TEXT NOT NULL, report TEXT NOT NULL, hash TEXT NOT NULL,
 event_id TEXT NOT NULL UNIQUE REFERENCES events(id), at INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS immutable_research BEFORE UPDATE ON research_reports BEGIN SELECT RAISE(ABORT,'研究结果只允许追加'); END;
CREATE TRIGGER IF NOT EXISTS permanent_research BEFORE DELETE ON research_reports BEGIN SELECT RAISE(ABORT,'研究结果只允许追加'); END;

-- 初次引入体检时跳过历史消息，不因升级唤起检查者。
CREATE TABLE IF NOT EXISTS health_cursor(id INTEGER PRIMARY KEY CHECK(id=1),cursor INTEGER NOT NULL);
INSERT OR IGNORE INTO health_cursor SELECT 1,coalesce(max(seq),0) FROM messages;
CREATE TABLE IF NOT EXISTS health_checks(
 message_id TEXT PRIMARY KEY,goal_id TEXT NOT NULL,receipt TEXT NOT NULL,at INTEGER NOT NULL,
 decisions TEXT NOT NULL,response_ms INTEGER,review TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS health_due ON health_checks(review,goal_id,at);

-- 一条原始委托和它的下游共享清单。回执与清单项在同一事务落库。
CREATE TABLE IF NOT EXISTS work_lists(
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),flow_id TEXT NOT NULL UNIQUE,source TEXT NOT NULL,
 mode TEXT NOT NULL DEFAULT 'question',project TEXT NOT NULL DEFAULT '',space TEXT NOT NULL DEFAULT '',
 base TEXT NOT NULL DEFAULT '',candidate TEXT NOT NULL DEFAULT '',files TEXT NOT NULL DEFAULT '[]',
 created_at INTEGER NOT NULL
);
-- 由桌面逐项确认的检查规则。分类来自交回候选的真实改动。
CREATE TABLE IF NOT EXISTS work_rules(
 id TEXT PRIMARY KEY,category TEXT NOT NULL,title TEXT NOT NULL,origin TEXT NOT NULL,
 created_at INTEGER NOT NULL,UNIQUE(category,title)
);
CREATE TABLE IF NOT EXISTS work_items(
 id TEXT PRIMARY KEY,list_id TEXT NOT NULL REFERENCES work_lists(task_id),
 section TEXT NOT NULL CHECK(section IN ('do','check','deliver','clean')),
 kind TEXT NOT NULL,title TEXT NOT NULL,reason TEXT NOT NULL DEFAULT '',
 owner TEXT NOT NULL DEFAULT '',reserved_group TEXT NOT NULL DEFAULT '',
 job_id TEXT NOT NULL DEFAULT '',target_task TEXT NOT NULL DEFAULT '',
 resource TEXT NOT NULL DEFAULT '',proof TEXT NOT NULL DEFAULT '',
 created_at INTEGER NOT NULL,completed_at INTEGER
);
CREATE INDEX IF NOT EXISTS work_by_list ON work_items(list_id,section);
CREATE UNIQUE INDEX IF NOT EXISTS work_by_job ON work_items(job_id) WHERE job_id<>'';
CREATE UNIQUE INDEX IF NOT EXISTS work_proof ON work_items(list_id,kind,resource) WHERE section<>'do';
-- 复核交回和下游交回产生新回合，沿原始委派保留负责人和返回地址。
CREATE TABLE IF NOT EXISTS work_turns(
 job_id TEXT PRIMARY KEY REFERENCES jobs(id),item_id TEXT NOT NULL REFERENCES work_items(id),
 source_job TEXT NOT NULL REFERENCES jobs(id)
);
CREATE INDEX IF NOT EXISTS work_turn_item ON work_turns(item_id);
-- 同版复核只有最后一份交回且发起回合结束后才能结算。原始请求和回执保留在事件里。
CREATE TABLE IF NOT EXISTS work_reviews(
 request TEXT PRIMARY KEY,list_id TEXT NOT NULL REFERENCES work_lists(task_id),
 tree_hash TEXT NOT NULL,verdict TEXT NOT NULL DEFAULT '',receipt TEXT NOT NULL DEFAULT '',
 summary TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS work_review_open ON work_reviews(list_id,summary);
-- 宿主维护的检查环境。阻塞期间保留回合和候选，不向成员重复派发。
CREATE TABLE IF NOT EXISTS work_blocks(
 list_id TEXT PRIMARY KEY REFERENCES work_lists(task_id),code TEXT NOT NULL,
 issue TEXT NOT NULL,reason TEXT NOT NULL,retry_at INTEGER NOT NULL,
 pending TEXT NOT NULL DEFAULT ''
);
-- 仅存正式复跑的结果。调用回执另行记录，复用不重算、不跨项目读取输出。
CREATE TABLE IF NOT EXISTS work_checks(
 scope TEXT NOT NULL,tree_hash TEXT NOT NULL,spec TEXT NOT NULL,
 receipt TEXT PRIMARY KEY,job_id TEXT NOT NULL,call_id TEXT NOT NULL,result TEXT NOT NULL,
 UNIQUE(scope,tree_hash,spec)
);

-- 用户还在等第一次正式回复时，后台修复和独立复跑先让出名额。
CREATE VIEW IF NOT EXISTS foreground_waiting AS
 SELECT l.task_id FROM work_lists l JOIN tasks t ON t.id=l.task_id
 JOIN work_items i ON i.list_id=l.task_id AND i.kind='reply' AND i.completed_at IS NULL
 LEFT JOIN goals g ON g.id=t.goal_id
 WHERE t.origin='human' AND t.state IN ('queued','running','waiting') AND coalesce(g.state,'active')='active';

-- 只在最后一项产出交回后执行规则。失败也有凭证，交给协调者处理，不循环重跑。
CREATE VIEW IF NOT EXISTS work_due AS
 SELECT i.id,i.list_id,l.flow_id,l.space,l.candidate,i.resource,i.created_at,
   (SELECT json_extract(e.data,'$.tree_hash') FROM events e WHERE e.kind='work.candidate'
      AND e.task_id=l.task_id AND json_extract(e.data,'$.space')=l.space AND json_extract(e.data,'$.commit')=l.candidate
      AND json_extract(e.data,'$.rev')=t.rev ORDER BY e.seq DESC LIMIT 1) tree_hash
 FROM work_items i JOIN work_lists l ON l.task_id=i.list_id JOIN tasks t ON t.id=i.list_id
 LEFT JOIN goals g ON g.id=t.goal_id
 WHERE i.kind='host' AND i.owner='host' AND i.proof='' AND l.candidate<>'' AND l.candidate<>l.base
   AND t.state IN ('running','queued','waiting') AND coalesce(g.state,'active')='active'
   AND NOT EXISTS(SELECT 1 FROM work_items d WHERE d.list_id=i.list_id AND d.section='do' AND d.completed_at IS NULL)
   AND NOT EXISTS(SELECT 1 FROM work_blocks b WHERE b.list_id=i.list_id);

CREATE TABLE IF NOT EXISTS work_merges(
 list_id TEXT PRIMARY KEY REFERENCES work_lists(task_id),rev INTEGER NOT NULL,space TEXT NOT NULL,
 project TEXT NOT NULL,candidate TEXT NOT NULL,tree_hash TEXT NOT NULL,queued_at INTEGER NOT NULL,
 stage TEXT NOT NULL DEFAULT 'queued',merged TEXT NOT NULL DEFAULT '',suite TEXT NOT NULL DEFAULT '',
 base TEXT NOT NULL DEFAULT '',remote TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS work_merge_order ON work_merges(stage,queued_at);
CREATE TABLE IF NOT EXISTS work_suites(
 project TEXT NOT NULL,base TEXT NOT NULL,tree TEXT NOT NULL,
 receipt TEXT NOT NULL,passed INTEGER NOT NULL,summary TEXT NOT NULL,
 PRIMARY KEY(project,base,tree)
);
CREATE TABLE IF NOT EXISTS work_releases(
 commit_id TEXT PRIMARY KEY,source_rev INTEGER NOT NULL,stage TEXT NOT NULL,manifest TEXT NOT NULL,
 proposal TEXT NOT NULL,updated_at INTEGER NOT NULL
);
-- 观察从实际加载开始。问题重开后保留原清单，直到宿主登记回退清单。
CREATE TABLE IF NOT EXISTS work_observations(
 issue TEXT PRIMARY KEY REFERENCES problems(id),list_id TEXT NOT NULL REFERENCES work_lists(task_id),
 signal TEXT NOT NULL REFERENCES problem_signals(id),adopted INTEGER NOT NULL,since INTEGER NOT NULL,
 baseline TEXT NOT NULL,comparison TEXT NOT NULL DEFAULT '{}'
);
