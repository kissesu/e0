-- 仅在新建空库执行。每次连接重新开启外键。
PRAGMA foreign_keys=ON;
PRAGMA journal_mode=WAL;
PRAGMA synchronous=FULL;
BEGIN IMMEDIATE;
-- 实例根
CREATE TABLE "root" (
  instance_id TEXT,
  singleton INTEGER NOT NULL CHECK(singleton>0),
  lineage TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY(instance_id),
  CHECK(singleton=1),
  UNIQUE(singleton)
) STRICT;
-- 实例代次
CREATE TABLE "instance" (
  instance_id TEXT,
  epoch INTEGER CHECK(epoch>0),
  channel TEXT NOT NULL,
  root_key TEXT NOT NULL,
  protocol TEXT NOT NULL,
  build_id TEXT NOT NULL,
  PRIMARY KEY(instance_id,epoch),
  FOREIGN KEY(instance_id) REFERENCES "root"(instance_id),
  FOREIGN KEY(build_id) REFERENCES "build"(build_id)
) STRICT;
-- 构建身份
CREATE TABLE "build" (
  build_id TEXT,
  desktop TEXT NOT NULL,
  resources TEXT NOT NULL,
  daemon TEXT NOT NULL,
  channel TEXT NOT NULL,
  compatible_schema TEXT NOT NULL,
  PRIMARY KEY(build_id)
) STRICT;
-- 操作主体
CREATE TABLE "actor" (
  actor_id TEXT,
  instance_id TEXT NOT NULL,
  channel TEXT NOT NULL,
  origin TEXT NOT NULL,
  verify_method TEXT NOT NULL,
  verified_at INTEGER,
  PRIMARY KEY(actor_id),
  FOREIGN KEY(instance_id) REFERENCES "root"(instance_id)
) STRICT;
-- 项目
CREATE TABLE "project" (
  project_id TEXT,
  repo_key TEXT NOT NULL,
  display_name TEXT NOT NULL,
  scope_rev INTEGER NOT NULL CHECK(scope_rev>0),
  PRIMARY KEY(project_id),
  UNIQUE(repo_key)
) STRICT;
-- 可信规则
CREATE TABLE "policy" (
  policy_id TEXT,
  revision INTEGER CHECK(revision>0),
  source TEXT NOT NULL,
  protected_scope TEXT NOT NULL,
  integrity TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 0 CHECK(enabled IN (0,1)),
  PRIMARY KEY(policy_id,revision)
) STRICT;
-- 控制状态
CREATE TABLE "control" (
  project_id TEXT,
  control_rev INTEGER CHECK(control_rev>0),
  pilot_enabled INTEGER NOT NULL DEFAULT 0 CHECK(pilot_enabled IN (0,1)),
  paused INTEGER NOT NULL DEFAULT 0 CHECK(paused IN (0,1)),
  owner TEXT NOT NULL,
  PRIMARY KEY(project_id,control_rev),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(owner) REFERENCES "actor"(actor_id)
) STRICT;
-- 命令收据
CREATE TABLE "request" (
  receipt_id TEXT,
  instance_id TEXT NOT NULL,
  scope TEXT NOT NULL,
  actor_id TEXT NOT NULL,
  target TEXT NOT NULL,
  request_id TEXT NOT NULL,
  expected_rev INTEGER CHECK(expected_rev>=0),
  args_digest TEXT NOT NULL,
  result_ref TEXT,
  PRIMARY KEY(receipt_id),
  UNIQUE(instance_id,scope,actor_id,target,request_id),
  FOREIGN KEY(instance_id) REFERENCES "root"(instance_id),
  FOREIGN KEY(actor_id) REFERENCES "actor"(actor_id)
) STRICT;
-- 副作用意图
CREATE TABLE "intent" (
  intent_id TEXT,
  receipt_id TEXT NOT NULL,
  action TEXT NOT NULL,
  target TEXT NOT NULL,
  expected_state TEXT NOT NULL,
  outcome TEXT NOT NULL CHECK(outcome IN ('pending','unknown','done','failed')),
  PRIMARY KEY(intent_id),
  UNIQUE(receipt_id,action,target),
  FOREIGN KEY(receipt_id) REFERENCES "request"(receipt_id)
) STRICT;
-- 已提交事件
CREATE TABLE "event" (
  instance_id TEXT,
  scope_kind TEXT CHECK(scope_kind IN ('project','bot','instance')),
  scope_id TEXT,
  seq INTEGER CHECK(seq>0),
  epoch INTEGER NOT NULL CHECK(epoch>0),
  entity TEXT NOT NULL,
  revision INTEGER NOT NULL CHECK(revision>=0),
  origin TEXT NOT NULL,
  trace_id TEXT,
  payload_ref TEXT,
  PRIMARY KEY(instance_id,scope_kind,scope_id,seq),
  FOREIGN KEY(instance_id,epoch) REFERENCES "instance"(instance_id,epoch)
) STRICT;
-- 待通知项
CREATE TABLE "outbox" (
  instance_id TEXT,
  scope_kind TEXT,
  scope_id TEXT,
  seq INTEGER CHECK(seq>0),
  internal_consumer TEXT,
  state TEXT NOT NULL CHECK(state IN ('pending','sent')),
  retries INTEGER NOT NULL CHECK(retries>=0),
  next_at INTEGER NOT NULL,
  PRIMARY KEY(instance_id,scope_kind,scope_id,seq,internal_consumer),
  FOREIGN KEY(instance_id,scope_kind,scope_id,seq) REFERENCES "event"(instance_id,scope_kind,scope_id,seq)
) STRICT;
-- 订阅游标
CREATE TABLE "cursor" (
  instance_id TEXT,
  consumer_id TEXT,
  scope TEXT,
  cursor_token TEXT NOT NULL,
  auth_rev INTEGER NOT NULL CHECK(auth_rev>0),
  snapshot_rev INTEGER NOT NULL CHECK(snapshot_rev>=0),
  PRIMARY KEY(instance_id,consumer_id,scope),
  FOREIGN KEY(instance_id) REFERENCES "root"(instance_id)
) STRICT;
-- 独立文件引用
CREATE TABLE "blob" (
  blob_id TEXT,
  project_id TEXT,
  owner_ref TEXT NOT NULL,
  digest TEXT NOT NULL,
  size INTEGER NOT NULL CHECK(size>=0),
  kind TEXT NOT NULL,
  ref_count INTEGER NOT NULL CHECK(ref_count>=0),
  PRIMARY KEY(blob_id),
  UNIQUE(project_id,blob_id),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id)
) STRICT;
-- Bot 身份
CREATE TABLE "bot" (
  bot_id TEXT,
  instance_id TEXT NOT NULL,
  kind TEXT NOT NULL CHECK(kind IN ('general','domain')),
  name TEXT NOT NULL,
  head_rev INTEGER NOT NULL CHECK(head_rev>0),
  state TEXT NOT NULL CHECK(state IN ('enabled','disabled','retired')),
  created_at INTEGER NOT NULL,
  PRIMARY KEY(bot_id),
  FOREIGN KEY(instance_id) REFERENCES "root"(instance_id),
  FOREIGN KEY(bot_id,head_rev) REFERENCES "bot_revision"(bot_id,revision) DEFERRABLE INITIALLY DEFERRED
) STRICT;
-- 职责修订
CREATE TABLE "bot_revision" (
  bot_id TEXT,
  revision INTEGER CHECK(revision>0),
  purpose TEXT NOT NULL,
  boundaries TEXT NOT NULL,
  parent_rev INTEGER CHECK(parent_rev>0),
  changed_by TEXT NOT NULL,
  reason TEXT NOT NULL,
  PRIMARY KEY(bot_id,revision),
  CHECK(parent_rev IS NULL OR parent_rev<revision),
  FOREIGN KEY(bot_id) REFERENCES "bot"(bot_id),
  FOREIGN KEY(changed_by) REFERENCES "actor"(actor_id),
  FOREIGN KEY(bot_id,parent_rev) REFERENCES "bot_revision"(bot_id,revision)
) STRICT;
-- 项目绑定
CREATE TABLE "bot_project" (
  project_id TEXT,
  bot_id TEXT,
  scope_rev INTEGER CHECK(scope_rev>0),
  bot_rev INTEGER NOT NULL CHECK(bot_rev>0),
  purpose TEXT NOT NULL,
  expires_at INTEGER,
  state TEXT NOT NULL CHECK(state IN ('active','retired')),
  PRIMARY KEY(project_id,bot_id,scope_rev),
  UNIQUE(project_id,bot_id,scope_rev,bot_rev),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(bot_id,bot_rev) REFERENCES "bot_revision"(bot_id,revision)
) STRICT;
-- 单项暂停
CREATE TABLE "bot_control" (
  project_id TEXT,
  bot_id TEXT,
  scope_rev INTEGER CHECK(scope_rev>0),
  control_rev INTEGER CHECK(control_rev>0),
  paused INTEGER NOT NULL DEFAULT 0 CHECK(paused IN (0,1)),
  changed_by TEXT NOT NULL,
  PRIMARY KEY(project_id,bot_id,scope_rev,control_rev),
  FOREIGN KEY(project_id,bot_id,scope_rev) REFERENCES "bot_project"(project_id,bot_id,scope_rev),
  FOREIGN KEY(changed_by) REFERENCES "actor"(actor_id)
) STRICT;
-- Bot 控制快照
CREATE TABLE "bot_context" (
  bot_ctl_ref TEXT,
  project_id TEXT NOT NULL,
  bot_id TEXT NOT NULL,
  scope_rev INTEGER NOT NULL CHECK(scope_rev>0),
  control_rev INTEGER NOT NULL CHECK(control_rev>0),
  PRIMARY KEY(bot_ctl_ref),
  UNIQUE(project_id,bot_ctl_ref),
  UNIQUE(project_id,bot_id,bot_ctl_ref),
  FOREIGN KEY(project_id,bot_id,scope_rev,control_rev) REFERENCES "bot_control"(project_id,bot_id,scope_rev,control_rev)
) STRICT;
-- 长期目标
CREATE TABLE "goal" (
  project_id TEXT,
  goal_id TEXT,
  revision INTEGER CHECK(revision>0),
  bot_id TEXT,
  scope_rev INTEGER CHECK(scope_rev>0),
  source_id TEXT NOT NULL,
  confirmed_by TEXT,
  expires_at INTEGER,
  state TEXT NOT NULL CHECK(state IN ('proposed','confirmed','revoked')),
  PRIMARY KEY(project_id,goal_id,revision),
  CHECK((bot_id IS NULL)=(scope_rev IS NULL)),
  CHECK(state<>'confirmed' OR confirmed_by IS NOT NULL),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(project_id,bot_id,scope_rev) REFERENCES "bot_project"(project_id,bot_id,scope_rev),
  FOREIGN KEY(confirmed_by) REFERENCES "actor"(actor_id)
) STRICT;
-- 拆合映射
CREATE TABLE "mapping" (
  mapping_id TEXT,
  item_id TEXT,
  from_bot TEXT NOT NULL,
  from_rev INTEGER NOT NULL CHECK(from_rev>0),
  to_bot TEXT NOT NULL,
  to_rev INTEGER NOT NULL CHECK(to_rev>0),
  object_ref TEXT NOT NULL,
  decision_id TEXT NOT NULL,
  expected_rev INTEGER NOT NULL CHECK(expected_rev>=0),
  applied_rev INTEGER CHECK(applied_rev>=0),
  state TEXT NOT NULL,
  inverse_ref TEXT,
  PRIMARY KEY(mapping_id,item_id),
  FOREIGN KEY(from_bot,from_rev) REFERENCES "bot_revision"(bot_id,revision),
  FOREIGN KEY(to_bot,to_rev) REFERENCES "bot_revision"(bot_id,revision),
  FOREIGN KEY(decision_id) REFERENCES "decision"(decision_id)
) STRICT;
-- 技能清单
CREATE TABLE "skill" (
  skill_id TEXT,
  version INTEGER CHECK(version>0),
  purpose TEXT NOT NULL,
  required_scope TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 0 CHECK(enabled IN (0,1)),
  PRIMARY KEY(skill_id,version)
) STRICT;
-- 技能选择
CREATE TABLE "skill_load" (
  brief_id TEXT,
  skill_id TEXT,
  version INTEGER CHECK(version>0),
  bot_id TEXT,
  bot_rev INTEGER CHECK(bot_rev>0),
  purpose TEXT NOT NULL,
  selected INTEGER NOT NULL DEFAULT 0 CHECK(selected IN (0,1)),
  reason TEXT NOT NULL,
  PRIMARY KEY(brief_id,skill_id,version),
  CHECK((bot_id IS NULL)=(bot_rev IS NULL)),
  FOREIGN KEY(brief_id) REFERENCES "brief"(brief_id),
  FOREIGN KEY(skill_id,version) REFERENCES "skill"(skill_id,version),
  FOREIGN KEY(bot_id,bot_rev) REFERENCES "bot_revision"(bot_id,revision)
) STRICT;
-- 任务
CREATE TABLE "task" (
  project_id TEXT,
  task_id TEXT,
  display_no INTEGER NOT NULL CHECK(display_no>0),
  head_rev INTEGER NOT NULL CHECK(head_rev>0),
  status TEXT NOT NULL CHECK(status IN ('pending','ready','claimed','running','merging','delivered','blocked','failed','stopped','abandoned')),
  source_id TEXT,
  priority INTEGER NOT NULL CHECK(priority>=0),
  PRIMARY KEY(project_id,task_id),
  UNIQUE(project_id,display_no),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(project_id,task_id,head_rev) REFERENCES "revision"(project_id,task_id,revision) DEFERRABLE INITIALLY DEFERRED,
  FOREIGN KEY(project_id,source_id) REFERENCES "proposal"(project_id,proposal_id)
) STRICT;
-- 任务修订
CREATE TABLE "revision" (
  project_id TEXT,
  task_id TEXT,
  revision INTEGER CHECK(revision>0),
  goal_id TEXT,
  goal_rev INTEGER CHECK(goal_rev>0),
  title TEXT NOT NULL,
  scope TEXT NOT NULL,
  acceptance TEXT NOT NULL,
  changed_by TEXT NOT NULL,
  PRIMARY KEY(project_id,task_id,revision),
  CHECK((goal_id IS NULL)=(goal_rev IS NULL)),
  FOREIGN KEY(project_id,task_id) REFERENCES "task"(project_id,task_id),
  FOREIGN KEY(project_id,goal_id,goal_rev) REFERENCES "goal"(project_id,goal_id,revision),
  FOREIGN KEY(changed_by) REFERENCES "actor"(actor_id)
) STRICT;
-- 任务责任
CREATE TABLE "bot_role" (
  project_id TEXT,
  task_id TEXT,
  revision INTEGER CHECK(revision>0),
  bot_id TEXT,
  role_rev INTEGER CHECK(role_rev>0),
  bot_rev INTEGER NOT NULL CHECK(bot_rev>0),
  scope_rev INTEGER NOT NULL CHECK(scope_rev>0),
  role TEXT NOT NULL CHECK(role IN ('lead','assist')),
  state TEXT NOT NULL CHECK(state IN ('active','ended')),
  PRIMARY KEY(project_id,task_id,revision,bot_id,role_rev),
  FOREIGN KEY(project_id,task_id,revision) REFERENCES "revision"(project_id,task_id,revision),
  FOREIGN KEY(project_id,bot_id,scope_rev,bot_rev) REFERENCES "bot_project"(project_id,bot_id,scope_rev,bot_rev)
) STRICT;
-- 前置关系
CREATE TABLE "dependency" (
  project_id TEXT,
  task_id TEXT,
  prerequisite_id TEXT,
  evidence_id TEXT,
  status TEXT NOT NULL,
  checked_rev INTEGER CHECK(checked_rev>0),
  PRIMARY KEY(project_id,task_id,prerequisite_id),
  CHECK(task_id<>prerequisite_id),
  FOREIGN KEY(project_id,task_id) REFERENCES "task"(project_id,task_id),
  FOREIGN KEY(project_id,prerequisite_id) REFERENCES "task"(project_id,task_id),
  FOREIGN KEY(project_id,evidence_id) REFERENCES "delivery"(project_id,delivery_id)
) STRICT;
-- 基线检查
CREATE TABLE "baseline" (
  check_id TEXT,
  project_id TEXT NOT NULL,
  capability TEXT NOT NULL,
  ref TEXT NOT NULL,
  result TEXT NOT NULL,
  evidence_id TEXT NOT NULL,
  PRIMARY KEY(check_id),
  UNIQUE(project_id,check_id),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(project_id,evidence_id) REFERENCES "blob"(project_id,blob_id)
) STRICT;
-- 提案
CREATE TABLE "proposal" (
  proposal_id TEXT,
  project_id TEXT NOT NULL,
  finding_id TEXT NOT NULL,
  bot_id TEXT,
  scope_rev INTEGER CHECK(scope_rev>0),
  goal_id TEXT,
  goal_rev INTEGER CHECK(goal_rev>0),
  task_id TEXT,
  expected_rev INTEGER CHECK(expected_rev>0),
  adopter TEXT,
  decision_id TEXT,
  grant_id TEXT,
  consumed_at INTEGER,
  PRIMARY KEY(proposal_id),
  CHECK((goal_id IS NULL)=(goal_rev IS NULL)),
  CHECK((bot_id IS NULL)=(scope_rev IS NULL)),
  UNIQUE(project_id,proposal_id),
  CHECK((consumed_at IS NULL AND adopter IS NULL AND decision_id IS NULL AND grant_id IS NULL) OR (consumed_at IS NOT NULL AND task_id IS NOT NULL AND adopter IS NOT NULL AND ((decision_id IS NOT NULL)+(grant_id IS NOT NULL))=1)),
  FOREIGN KEY(project_id,finding_id) REFERENCES "finding"(project_id,finding_id),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(project_id,goal_id,goal_rev) REFERENCES "goal"(project_id,goal_id,revision),
  FOREIGN KEY(project_id,task_id) REFERENCES "task"(project_id,task_id),
  FOREIGN KEY(project_id,bot_id,scope_rev) REFERENCES "bot_project"(project_id,bot_id,scope_rev),
  FOREIGN KEY(adopter) REFERENCES "actor"(actor_id),
  FOREIGN KEY(project_id,decision_id) REFERENCES "decision"(project_id,decision_id),
  FOREIGN KEY(project_id,grant_id) REFERENCES "grant"(project_id,grant_id)
) STRICT;
-- 本人待办
CREATE TABLE "notice" (
  notice_id TEXT,
  project_id TEXT NOT NULL,
  reason TEXT NOT NULL,
  target_rev INTEGER NOT NULL CHECK(target_rev>0),
  decision_id TEXT,
  state TEXT NOT NULL,
  PRIMARY KEY(notice_id),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(project_id,decision_id) REFERENCES "decision"(project_id,decision_id)
) STRICT;
-- 模型绑定
CREATE TABLE "model" (
  binding_id TEXT,
  role TEXT NOT NULL,
  requested TEXT NOT NULL,
  actual TEXT,
  provider TEXT NOT NULL,
  evidence_id TEXT,
  PRIMARY KEY(binding_id),
  FOREIGN KEY(evidence_id) REFERENCES "blob"(blob_id)
) STRICT;
-- 执行尝试
CREATE TABLE "attempt" (
  attempt_id TEXT,
  project_id TEXT NOT NULL,
  task_id TEXT NOT NULL,
  revision INTEGER NOT NULL CHECK(revision>0),
  control_rev INTEGER NOT NULL CHECK(control_rev>0),
  writer_epoch INTEGER NOT NULL CHECK(writer_epoch>0),
  binding_id TEXT NOT NULL,
  bot_ctl_ref TEXT,
  state TEXT NOT NULL CHECK(state IN ('claimed','running','merging','closed','isolated')),
  mode TEXT NOT NULL CHECK(mode IN ('manual','auto')),
  PRIMARY KEY(attempt_id),
  UNIQUE(project_id,attempt_id),
  FOREIGN KEY(project_id,task_id,revision) REFERENCES "revision"(project_id,task_id,revision),
  FOREIGN KEY(project_id,control_rev) REFERENCES "control"(project_id,control_rev),
  FOREIGN KEY(binding_id) REFERENCES "model"(binding_id),
  FOREIGN KEY(project_id,bot_ctl_ref) REFERENCES "bot_context"(project_id,bot_ctl_ref)
) STRICT;
-- 执行租约
CREATE TABLE "lease" (
  lease_id TEXT,
  project_id TEXT NOT NULL,
  attempt_id TEXT NOT NULL,
  writer_epoch INTEGER NOT NULL CHECK(writer_epoch>0),
  holder TEXT NOT NULL,
  scope TEXT NOT NULL,
  expires_at INTEGER NOT NULL,
  revoked_at INTEGER,
  PRIMARY KEY(lease_id),
  UNIQUE(attempt_id,writer_epoch),
  UNIQUE(project_id,attempt_id,writer_epoch),
  FOREIGN KEY(project_id,attempt_id) REFERENCES "attempt"(project_id,attempt_id)
) STRICT;
-- 进程身份
CREATE TABLE "process" (
  process_id TEXT,
  project_id TEXT NOT NULL,
  attempt_id TEXT NOT NULL,
  group_id TEXT NOT NULL,
  os_pid INTEGER NOT NULL CHECK(os_pid>0),
  start_identity TEXT NOT NULL,
  state TEXT NOT NULL,
  PRIMARY KEY(process_id),
  FOREIGN KEY(project_id,attempt_id) REFERENCES "attempt"(project_id,attempt_id)
) STRICT;
-- 工作区
CREATE TABLE "workspace" (
  workspace_id TEXT,
  project_id TEXT NOT NULL,
  repo_key TEXT NOT NULL,
  attempt_id TEXT NOT NULL,
  path_key TEXT NOT NULL,
  base_ref TEXT NOT NULL,
  creation_id TEXT,
  state TEXT NOT NULL,
  PRIMARY KEY(workspace_id),
  FOREIGN KEY(project_id,attempt_id) REFERENCES "attempt"(project_id,attempt_id)
) STRICT;
-- 容量预留
CREATE TABLE "reservation" (
  reservation_id TEXT,
  intent_id TEXT NOT NULL,
  attempt_id TEXT,
  volume TEXT NOT NULL,
  project_id TEXT NOT NULL,
  bytes INTEGER NOT NULL CHECK(bytes>=0),
  expires_at INTEGER NOT NULL,
  PRIMARY KEY(reservation_id),
  UNIQUE(intent_id,volume),
  FOREIGN KEY(intent_id) REFERENCES "intent"(intent_id),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(project_id,attempt_id) REFERENCES "attempt"(project_id,attempt_id)
) STRICT;
-- 再生缓存
CREATE TABLE "cache" (
  cache_id TEXT,
  scope TEXT NOT NULL,
  owner_ref TEXT NOT NULL,
  active_refs INTEGER NOT NULL CHECK(active_refs>=0),
  bytes INTEGER NOT NULL CHECK(bytes>=0),
  reclaimable INTEGER NOT NULL DEFAULT 0 CHECK(reclaimable IN (0,1)),
  PRIMARY KEY(cache_id)
) STRICT;
-- 恢复计划
CREATE TABLE "retry" (
  retry_id TEXT,
  project_id TEXT NOT NULL,
  attempt_id TEXT NOT NULL,
  reason TEXT NOT NULL,
  count INTEGER NOT NULL CHECK(count>=0),
  due_at INTEGER NOT NULL,
  budget INTEGER NOT NULL CHECK(budget>=0),
  state TEXT NOT NULL,
  PRIMARY KEY(retry_id),
  FOREIGN KEY(project_id,attempt_id) REFERENCES "attempt"(project_id,attempt_id)
) STRICT;
-- 交付候选
CREATE TABLE "candidate" (
  candidate_id TEXT,
  project_id TEXT NOT NULL,
  attempt_id TEXT NOT NULL,
  writer_epoch INTEGER NOT NULL CHECK(writer_epoch>0),
  base_ref TEXT NOT NULL,
  head_ref TEXT NOT NULL,
  policy_id TEXT NOT NULL,
  policy_rev INTEGER NOT NULL CHECK(policy_rev>0),
  scope TEXT NOT NULL,
  protected INTEGER NOT NULL DEFAULT 0 CHECK(protected IN (0,1)),
  PRIMARY KEY(candidate_id),
  UNIQUE(project_id,candidate_id),
  UNIQUE(project_id,candidate_id,attempt_id,writer_epoch),
  FOREIGN KEY(project_id,attempt_id,writer_epoch) REFERENCES "lease"(project_id,attempt_id,writer_epoch),
  FOREIGN KEY(policy_id,policy_rev) REFERENCES "policy"(policy_id,revision)
) STRICT;
-- 本人决定
CREATE TABLE "decision" (
  decision_id TEXT,
  actor_id TEXT NOT NULL,
  project_id TEXT,
  action TEXT NOT NULL,
  target_digest TEXT NOT NULL,
  candidate_id TEXT,
  attempt_id TEXT,
  control_rev INTEGER CHECK(control_rev>0),
  bot_ctl_ref TEXT,
  writer_epoch INTEGER CHECK(writer_epoch>0),
  expiry INTEGER NOT NULL,
  uses INTEGER NOT NULL CHECK(uses>0),
  revoked_at INTEGER,
  PRIMARY KEY(decision_id),
  CHECK((attempt_id IS NULL)=(writer_epoch IS NULL)),
  UNIQUE(project_id,decision_id),
  CHECK(candidate_id IS NULL OR (attempt_id IS NOT NULL AND control_rev IS NOT NULL)),
  CHECK(project_id IS NOT NULL OR (attempt_id IS NULL AND bot_ctl_ref IS NULL AND control_rev IS NULL)),
  CHECK(action NOT IN ('merge','accept','test') OR (candidate_id IS NOT NULL AND uses=1)),
  FOREIGN KEY(actor_id) REFERENCES "actor"(actor_id),
  FOREIGN KEY(project_id,control_rev) REFERENCES "control"(project_id,control_rev),
  FOREIGN KEY(project_id,bot_ctl_ref) REFERENCES "bot_context"(project_id,bot_ctl_ref),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(project_id,attempt_id,writer_epoch) REFERENCES "lease"(project_id,attempt_id,writer_epoch),
  FOREIGN KEY(project_id,candidate_id,attempt_id,writer_epoch) REFERENCES "candidate"(project_id,candidate_id,attempt_id,writer_epoch)
) STRICT;
-- 有效授权
CREATE TABLE "grant" (
  grant_id TEXT,
  actor_id TEXT NOT NULL,
  project_id TEXT NOT NULL,
  subject_kind TEXT NOT NULL CHECK(subject_kind IN ('bot','actor')),
  subject_actor TEXT,
  bot_id TEXT,
  scope_rev INTEGER CHECK(scope_rev>0),
  decision_id TEXT NOT NULL,
  action TEXT NOT NULL,
  target TEXT NOT NULL,
  scope TEXT NOT NULL,
  expires_at INTEGER NOT NULL,
  revoked_at INTEGER,
  PRIMARY KEY(grant_id),
  UNIQUE(project_id,grant_id),
  CHECK((bot_id IS NULL)=(scope_rev IS NULL)),
  CHECK((subject_kind='actor' AND subject_actor IS NOT NULL AND bot_id IS NULL) OR (subject_kind='bot' AND bot_id IS NOT NULL AND subject_actor IS NULL)),
  FOREIGN KEY(actor_id) REFERENCES "actor"(actor_id),
  FOREIGN KEY(subject_actor) REFERENCES "actor"(actor_id),
  FOREIGN KEY(project_id,bot_id,scope_rev) REFERENCES "bot_project"(project_id,bot_id,scope_rev),
  FOREIGN KEY(project_id,decision_id) REFERENCES "decision"(project_id,decision_id)
) STRICT;
-- 授权消费
CREATE TABLE "decision_use" (
  decision_id TEXT,
  use_no INTEGER CHECK(use_no>0),
  receipt_id TEXT NOT NULL,
  project_id TEXT NOT NULL,
  action TEXT NOT NULL,
  candidate_id TEXT,
  target_digest TEXT NOT NULL,
  used_at INTEGER NOT NULL,
  PRIMARY KEY(decision_id,use_no),
  UNIQUE(decision_id,receipt_id),
  FOREIGN KEY(project_id,decision_id) REFERENCES "decision"(project_id,decision_id),
  FOREIGN KEY(receipt_id) REFERENCES "request"(receipt_id),
  FOREIGN KEY(project_id,candidate_id) REFERENCES "candidate"(project_id,candidate_id)
) STRICT;
-- 独立复核
CREATE TABLE "review" (
  review_id TEXT,
  project_id TEXT NOT NULL,
  candidate_id TEXT NOT NULL,
  reviewer TEXT NOT NULL,
  binding_id TEXT NOT NULL,
  model_proof TEXT,
  covered INTEGER NOT NULL DEFAULT 0 CHECK(covered IN (0,1)),
  verdict TEXT NOT NULL CHECK(verdict IN ('running','pass','owner','reject','incomplete')),
  page_count INTEGER NOT NULL CHECK(page_count>0),
  PRIMARY KEY(review_id),
  UNIQUE(project_id,candidate_id,review_id),
  FOREIGN KEY(project_id,candidate_id) REFERENCES "candidate"(project_id,candidate_id),
  FOREIGN KEY(binding_id) REFERENCES "model"(binding_id),
  FOREIGN KEY(reviewer) REFERENCES "actor"(actor_id)
) STRICT;
-- 复核意见
CREATE TABLE "review_issue" (
  review_id TEXT,
  ordinal INTEGER CHECK(ordinal>0),
  location TEXT NOT NULL,
  severity TEXT NOT NULL,
  evidence_ref TEXT NOT NULL,
  resolution TEXT,
  PRIMARY KEY(review_id,ordinal),
  FOREIGN KEY(review_id) REFERENCES "review"(review_id)
) STRICT;
-- 复核进度
CREATE TABLE "review_step" (
  review_id TEXT,
  ordinal INTEGER CHECK(ordinal>0),
  covered_ref TEXT NOT NULL,
  committed_at INTEGER NOT NULL,
  PRIMARY KEY(review_id,ordinal),
  FOREIGN KEY(review_id) REFERENCES "review"(review_id)
) STRICT;
-- 项目测试
CREATE TABLE "test" (
  test_id TEXT,
  project_id TEXT NOT NULL,
  candidate_id TEXT NOT NULL,
  review_id TEXT NOT NULL,
  baseline_id TEXT NOT NULL,
  permit_id TEXT,
  result TEXT NOT NULL CHECK(result IN ('pass','fail','blocked')),
  evidence_id TEXT NOT NULL,
  PRIMARY KEY(test_id),
  UNIQUE(project_id,candidate_id,test_id),
  FOREIGN KEY(project_id,candidate_id,review_id) REFERENCES "review"(project_id,candidate_id,review_id),
  FOREIGN KEY(project_id,baseline_id) REFERENCES "baseline"(project_id,check_id),
  FOREIGN KEY(project_id,permit_id) REFERENCES "decision"(project_id,decision_id),
  FOREIGN KEY(project_id,evidence_id) REFERENCES "blob"(project_id,blob_id)
) STRICT;
-- 主线核实事实
CREATE TABLE "merge_fact" (
  candidate_id TEXT,
  project_id TEXT NOT NULL,
  intent_id TEXT NOT NULL,
  actual_ref TEXT NOT NULL,
  verified_at INTEGER NOT NULL,
  decision_id TEXT,
  PRIMARY KEY(candidate_id),
  UNIQUE(intent_id),
  UNIQUE(project_id,candidate_id,actual_ref),
  FOREIGN KEY(project_id,candidate_id) REFERENCES "candidate"(project_id,candidate_id),
  FOREIGN KEY(intent_id) REFERENCES "intent"(intent_id),
  FOREIGN KEY(project_id,decision_id) REFERENCES "decision"(project_id,decision_id)
) STRICT;
-- 交付回执
CREATE TABLE "delivery" (
  delivery_id TEXT,
  project_id TEXT NOT NULL,
  candidate_id TEXT NOT NULL,
  actual_ref TEXT NOT NULL,
  test_id TEXT NOT NULL,
  decision_id TEXT,
  receipt_id TEXT NOT NULL,
  PRIMARY KEY(delivery_id),
  UNIQUE(project_id,delivery_id),
  UNIQUE(candidate_id),
  UNIQUE(receipt_id),
  FOREIGN KEY(project_id,candidate_id,actual_ref) REFERENCES "merge_fact"(project_id,candidate_id,actual_ref),
  FOREIGN KEY(project_id,candidate_id,test_id) REFERENCES "test"(project_id,candidate_id,test_id),
  FOREIGN KEY(project_id,decision_id) REFERENCES "decision"(project_id,decision_id),
  FOREIGN KEY(receipt_id) REFERENCES "request"(receipt_id)
) STRICT;
-- 晋级试验
CREATE TABLE "trial" (
  trial_id TEXT,
  project_id TEXT NOT NULL,
  build_id TEXT NOT NULL,
  candidate_id TEXT NOT NULL,
  decision_id TEXT NOT NULL,
  health TEXT NOT NULL,
  checkpoint TEXT NOT NULL,
  PRIMARY KEY(trial_id),
  FOREIGN KEY(build_id) REFERENCES "build"(build_id),
  FOREIGN KEY(project_id,candidate_id) REFERENCES "candidate"(project_id,candidate_id),
  FOREIGN KEY(project_id,decision_id) REFERENCES "decision"(project_id,decision_id)
) STRICT;
-- 运行信号
CREATE TABLE "signal" (
  signal_id TEXT,
  project_id TEXT NOT NULL,
  build_id TEXT NOT NULL,
  trace_id TEXT,
  observed_at INTEGER NOT NULL,
  kind TEXT NOT NULL,
  PRIMARY KEY(signal_id),
  UNIQUE(project_id,signal_id),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(build_id) REFERENCES "build"(build_id)
) STRICT;
-- 窗口关键帧
CREATE TABLE "frame" (
  frame_id TEXT,
  project_id TEXT NOT NULL,
  window_id TEXT NOT NULL,
  epoch INTEGER NOT NULL CHECK(epoch>0),
  scale INTEGER NOT NULL CHECK(scale>=0),
  area TEXT NOT NULL,
  blob_id TEXT NOT NULL,
  grant_id TEXT NOT NULL,
  PRIMARY KEY(frame_id),
  FOREIGN KEY(project_id,blob_id) REFERENCES "blob"(project_id,blob_id),
  FOREIGN KEY(project_id,grant_id) REFERENCES "grant"(project_id,grant_id)
) STRICT;
-- 发现
CREATE TABLE "finding" (
  finding_id TEXT,
  project_id TEXT NOT NULL,
  bot_id TEXT,
  signal_id TEXT,
  fingerprint TEXT NOT NULL,
  task_id TEXT,
  impact TEXT NOT NULL,
  status TEXT NOT NULL,
  PRIMARY KEY(finding_id),
  UNIQUE(project_id,finding_id),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(bot_id) REFERENCES "bot"(bot_id),
  FOREIGN KEY(project_id,signal_id) REFERENCES "signal"(project_id,signal_id),
  FOREIGN KEY(project_id,task_id) REFERENCES "task"(project_id,task_id)
) STRICT;
-- 生效验证
CREATE TABLE "verification" (
  verification_id TEXT,
  project_id TEXT NOT NULL,
  finding_id TEXT NOT NULL,
  delivery_id TEXT NOT NULL,
  runtime_build TEXT NOT NULL,
  observation TEXT NOT NULL,
  result TEXT NOT NULL,
  PRIMARY KEY(verification_id),
  FOREIGN KEY(project_id,finding_id) REFERENCES "finding"(project_id,finding_id),
  FOREIGN KEY(project_id,delivery_id) REFERENCES "delivery"(project_id,delivery_id),
  FOREIGN KEY(runtime_build) REFERENCES "build"(build_id)
) STRICT;
-- 诊断跨度
CREATE TABLE "trace" (
  trace_id TEXT,
  span_id TEXT,
  parent_span TEXT,
  origin TEXT NOT NULL,
  phase TEXT NOT NULL,
  began INTEGER NOT NULL,
  ended INTEGER,
  outcome TEXT,
  PRIMARY KEY(trace_id,span_id),
  FOREIGN KEY(trace_id,parent_span) REFERENCES "trace"(trace_id,span_id)
) STRICT;
-- 唤醒计划
CREATE TABLE "schedule" (
  plan_id TEXT,
  window_id TEXT,
  bot_id TEXT NOT NULL,
  project_id TEXT NOT NULL,
  goal_id TEXT,
  goal_rev INTEGER CHECK(goal_rev>0),
  trigger_kind TEXT NOT NULL,
  earliest INTEGER NOT NULL,
  due INTEGER NOT NULL,
  deadline INTEGER NOT NULL,
  max_count INTEGER NOT NULL CHECK(max_count>0),
  spent INTEGER NOT NULL CHECK(spent>=0),
  state TEXT NOT NULL,
  bot_ctl_ref TEXT NOT NULL,
  PRIMARY KEY(plan_id,window_id),
  CHECK((goal_id IS NULL)=(goal_rev IS NULL)),
  CHECK(earliest<=due AND due<=deadline),
  UNIQUE(project_id,plan_id,window_id),
  FOREIGN KEY(project_id,goal_id,goal_rev) REFERENCES "goal"(project_id,goal_id,revision),
  FOREIGN KEY(project_id,bot_id,bot_ctl_ref) REFERENCES "bot_context"(project_id,bot_id,bot_ctl_ref)
) STRICT;
-- 唤醒依据
CREATE TABLE "wake" (
  plan_id TEXT,
  window_id TEXT,
  trigger_id TEXT,
  reason TEXT NOT NULL,
  source_ref TEXT NOT NULL,
  observed_at INTEGER NOT NULL,
  result TEXT NOT NULL,
  PRIMARY KEY(plan_id,window_id,trigger_id),
  FOREIGN KEY(plan_id,window_id) REFERENCES "schedule"(plan_id,window_id)
) STRICT;
-- 研究试验
CREATE TABLE "research" (
  study_id TEXT,
  plan_id TEXT NOT NULL,
  window_id TEXT NOT NULL,
  controls TEXT NOT NULL,
  cost INTEGER CHECK(cost>=0),
  verdict TEXT,
  PRIMARY KEY(study_id),
  UNIQUE(plan_id,window_id),
  FOREIGN KEY(plan_id,window_id) REFERENCES "schedule"(plan_id,window_id)
) STRICT;
-- 策略试验
CREATE TABLE "experiment" (
  experiment_id TEXT,
  strategy TEXT NOT NULL,
  strategy_baseline TEXT,
  sample_size INTEGER NOT NULL CHECK(sample_size>=0),
  cost_delta INTEGER,
  pass_delta INTEGER,
  PRIMARY KEY(experiment_id),
  FOREIGN KEY(strategy_baseline) REFERENCES "experiment"(experiment_id)
) STRICT;
-- 用量账目
CREATE TABLE "usage" (
  usage_id TEXT,
  project_id TEXT NOT NULL,
  task_id TEXT,
  attempt_id TEXT,
  plan_id TEXT,
  window_id TEXT,
  charge_key TEXT NOT NULL,
  provider TEXT NOT NULL,
  quantity INTEGER CHECK(quantity>=0),
  cost INTEGER CHECK(cost>=0),
  PRIMARY KEY(usage_id),
  CHECK((plan_id IS NULL)=(window_id IS NULL)),
  UNIQUE(provider,charge_key),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(project_id,task_id) REFERENCES "task"(project_id,task_id),
  FOREIGN KEY(project_id,attempt_id) REFERENCES "attempt"(project_id,attempt_id),
  FOREIGN KEY(project_id,plan_id,window_id) REFERENCES "schedule"(project_id,plan_id,window_id)
) STRICT;
-- 受管会话
CREATE TABLE "session" (
  session_id TEXT,
  project_id TEXT NOT NULL,
  bot_id TEXT,
  bot_rev INTEGER CHECK(bot_rev>0),
  attempt_id TEXT,
  controller TEXT NOT NULL,
  recipient TEXT NOT NULL,
  binding_id TEXT NOT NULL,
  context_rev INTEGER NOT NULL CHECK(context_rev>0),
  PRIMARY KEY(session_id),
  CHECK((bot_id IS NULL)=(bot_rev IS NULL)),
  UNIQUE(project_id,session_id),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(project_id,attempt_id) REFERENCES "attempt"(project_id,attempt_id),
  FOREIGN KEY(bot_id,bot_rev) REFERENCES "bot_revision"(bot_id,revision),
  FOREIGN KEY(binding_id) REFERENCES "model"(binding_id)
) STRICT;
-- 会话回合
CREATE TABLE "turn" (
  turn_id TEXT,
  project_id TEXT NOT NULL,
  session_id TEXT NOT NULL,
  ordinal INTEGER NOT NULL CHECK(ordinal>0),
  provider_turn TEXT,
  state TEXT NOT NULL,
  final_id TEXT,
  PRIMARY KEY(turn_id),
  UNIQUE(session_id,ordinal),
  UNIQUE(session_id,provider_turn),
  UNIQUE(project_id,session_id,turn_id),
  UNIQUE(project_id,turn_id),
  FOREIGN KEY(project_id,session_id) REFERENCES "session"(project_id,session_id),
  FOREIGN KEY(session_id,turn_id,final_id) REFERENCES "message"(target_id,turn_id,message_id) DEFERRABLE INITIALLY DEFERRED
) STRICT;
-- 消息队列
CREATE TABLE "message" (
  message_id TEXT,
  project_id TEXT NOT NULL,
  target_id TEXT NOT NULL,
  request_id TEXT NOT NULL,
  receipt_id TEXT NOT NULL,
  negative_proof TEXT,
  turn_id TEXT,
  revision INTEGER NOT NULL CHECK(revision>0),
  body_ref TEXT,
  delivery_state TEXT NOT NULL CHECK(delivery_state IN ('queued','sending','unknown','accepted','completed','cancelled')),
  recall_mode TEXT NOT NULL CHECK(recall_mode IN ('use','skip')),
  context_rev INTEGER NOT NULL CHECK(context_rev>0),
  PRIMARY KEY(message_id),
  UNIQUE(target_id,request_id),
  UNIQUE(target_id,turn_id,message_id),
  UNIQUE(project_id,message_id),
  FOREIGN KEY(project_id,target_id) REFERENCES "session"(project_id,session_id),
  FOREIGN KEY(project_id,target_id,turn_id) REFERENCES "turn"(project_id,session_id,turn_id),
  FOREIGN KEY(receipt_id) REFERENCES "request"(receipt_id),
  FOREIGN KEY(project_id,body_ref) REFERENCES "blob"(project_id,blob_id)
) STRICT;
-- 消息附件顺序
CREATE TABLE "message_part" (
  project_id TEXT,
  message_id TEXT,
  revision INTEGER CHECK(revision>0),
  ordinal INTEGER CHECK(ordinal>=0),
  kind TEXT NOT NULL,
  blob_id TEXT NOT NULL,
  PRIMARY KEY(project_id,message_id,revision,ordinal),
  FOREIGN KEY(project_id,message_id) REFERENCES "message"(project_id,message_id),
  FOREIGN KEY(project_id,blob_id) REFERENCES "blob"(project_id,blob_id)
) STRICT;
-- 工具调用
CREATE TABLE "tool" (
  turn_id TEXT,
  call_id TEXT,
  project_id TEXT NOT NULL,
  attempt_id TEXT,
  tool_kind TEXT NOT NULL,
  args_ref TEXT,
  result_ref TEXT,
  status TEXT NOT NULL,
  PRIMARY KEY(turn_id,call_id),
  FOREIGN KEY(project_id,turn_id) REFERENCES "turn"(project_id,turn_id),
  FOREIGN KEY(project_id,attempt_id) REFERENCES "attempt"(project_id,attempt_id),
  FOREIGN KEY(project_id,args_ref) REFERENCES "blob"(project_id,blob_id),
  FOREIGN KEY(project_id,result_ref) REFERENCES "blob"(project_id,blob_id)
) STRICT;
-- 流式分片
CREATE TABLE "chunk" (
  turn_id TEXT,
  stream_id TEXT,
  seq INTEGER CHECK(seq>0),
  source TEXT NOT NULL,
  content_ref TEXT NOT NULL,
  gap INTEGER NOT NULL DEFAULT 0 CHECK(gap IN (0,1)),
  committed_at INTEGER NOT NULL,
  PRIMARY KEY(turn_id,stream_id,seq),
  FOREIGN KEY(turn_id) REFERENCES "turn"(turn_id)
) STRICT;
-- 恢复隔离状态
CREATE TABLE "memory_gate" (
  instance_id TEXT,
  lineage TEXT NOT NULL,
  applied_epoch INTEGER NOT NULL CHECK(applied_epoch>=0),
  state TEXT NOT NULL CHECK(state IN ('isolated','checking','rebuilding','ready','abandoned')),
  PRIMARY KEY(instance_id),
  FOREIGN KEY(instance_id) REFERENCES "root"(instance_id)
) STRICT;
-- 记忆分区
CREATE TABLE "memory_partition" (
  scope TEXT,
  instance_id TEXT NOT NULL,
  project_id TEXT,
  bot_id TEXT,
  binding_rev INTEGER CHECK(binding_rev>0),
  owner_ref TEXT,
  PRIMARY KEY(scope),
  CHECK((bot_id IS NULL)=(binding_rev IS NULL)),
  CHECK(project_id IS NOT NULL OR owner_ref IS NOT NULL),
  CHECK(bot_id IS NULL OR project_id IS NOT NULL),
  UNIQUE(scope,project_id),
  FOREIGN KEY(instance_id) REFERENCES "root"(instance_id),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(project_id,bot_id,binding_rev) REFERENCES "bot_project"(project_id,bot_id,scope_rev),
  FOREIGN KEY(owner_ref) REFERENCES "actor"(actor_id)
) STRICT;
-- 记忆设置
CREATE TABLE "memory_policy" (
  scope TEXT,
  policy_rev INTEGER CHECK(policy_rev>0),
  capture INTEGER NOT NULL DEFAULT 0 CHECK(capture IN (0,1)),
  recall INTEGER NOT NULL DEFAULT 0 CHECK(recall IN (0,1)),
  tidy_window TEXT,
  retention INTEGER NOT NULL CHECK(retention>=0),
  changed_by TEXT NOT NULL,
  PRIMARY KEY(scope,policy_rev),
  FOREIGN KEY(scope) REFERENCES "memory_partition"(scope),
  FOREIGN KEY(changed_by) REFERENCES "actor"(actor_id)
) STRICT;
-- 收录区间
CREATE TABLE "capture_span" (
  scope TEXT,
  start_seq INTEGER CHECK(start_seq>=0),
  end_seq INTEGER CHECK(end_seq>=0),
  policy_rev INTEGER NOT NULL CHECK(policy_rev>0),
  enabled INTEGER NOT NULL DEFAULT 0 CHECK(enabled IN (0,1)),
  PRIMARY KEY(scope,start_seq),
  CHECK(end_seq IS NULL OR end_seq>start_seq),
  FOREIGN KEY(scope,policy_rev) REFERENCES "memory_policy"(scope,policy_rev)
) STRICT;
-- 来源定位
CREATE TABLE "memory_source" (
  scope TEXT,
  source_id TEXT,
  source_rev INTEGER CHECK(source_rev>0),
  kind TEXT NOT NULL,
  author_kind TEXT NOT NULL CHECK(author_kind IN ('owner','model','tool','external','test')),
  actor_id TEXT,
  binding_id TEXT,
  proof TEXT NOT NULL,
  target_ref TEXT NOT NULL,
  turn_id TEXT,
  span TEXT NOT NULL,
  digest TEXT NOT NULL,
  visibility TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('valid','withdrawn')),
  start_seq INTEGER NOT NULL CHECK(start_seq>=0),
  source_seq INTEGER NOT NULL CHECK(source_seq>=0),
  PRIMARY KEY(scope,source_id,source_rev),
  CHECK((author_kind='owner')=(actor_id IS NOT NULL)),
  CHECK((author_kind='model')=(binding_id IS NOT NULL)),
  FOREIGN KEY(scope,start_seq) REFERENCES "capture_span"(scope,start_seq),
  FOREIGN KEY(actor_id) REFERENCES "actor"(actor_id),
  FOREIGN KEY(binding_id) REFERENCES "model"(binding_id),
  FOREIGN KEY(turn_id) REFERENCES "turn"(turn_id)
) STRICT;
-- 记忆修订
CREATE TABLE "memory" (
  memory_id TEXT,
  revision INTEGER CHECK(revision>0),
  kind TEXT NOT NULL CHECK(kind IN ('preference','fact','method','decision')),
  topic TEXT NOT NULL,
  body_ref TEXT,
  origin TEXT NOT NULL,
  confidence INTEGER NOT NULL CHECK(confidence>=0),
  validity INTEGER,
  counterexample TEXT,
  state TEXT NOT NULL CHECK(state IN ('pending','active','disputed','expired','disabled')),
  revoked_at INTEGER,
  PRIMARY KEY(memory_id,revision),
  CHECK(state<>'active' OR (body_ref IS NOT NULL AND revoked_at IS NULL)),
  FOREIGN KEY(body_ref) REFERENCES "blob"(blob_id)
) STRICT;
-- 记忆可见范围
CREATE TABLE "memory_scope" (
  memory_id TEXT,
  revision INTEGER CHECK(revision>0),
  scope_rev INTEGER CHECK(scope_rev>0),
  scope TEXT NOT NULL,
  purpose TEXT NOT NULL,
  grant_id TEXT,
  expires_at INTEGER,
  state TEXT NOT NULL CHECK(state IN ('active','revoked')),
  PRIMARY KEY(memory_id,revision,scope_rev),
  UNIQUE(scope,memory_id,revision,scope_rev),
  FOREIGN KEY(memory_id,revision) REFERENCES "memory"(memory_id,revision),
  FOREIGN KEY(scope) REFERENCES "memory_partition"(scope),
  FOREIGN KEY(grant_id) REFERENCES "grant"(grant_id)
) STRICT;
-- 来源与反例
CREATE TABLE "memory_link" (
  scope TEXT,
  memory_id TEXT,
  revision INTEGER CHECK(revision>0),
  scope_rev INTEGER CHECK(scope_rev>0),
  source_id TEXT,
  source_rev INTEGER CHECK(source_rev>0),
  relation TEXT NOT NULL CHECK(relation IN ('support','counter')),
  required INTEGER NOT NULL DEFAULT 0 CHECK(required IN (0,1)),
  PRIMARY KEY(scope,memory_id,revision,scope_rev,source_id,source_rev),
  FOREIGN KEY(scope,memory_id,revision,scope_rev) REFERENCES "memory_scope"(scope,memory_id,revision,scope_rev),
  FOREIGN KEY(scope,source_id,source_rev) REFERENCES "memory_source"(scope,source_id,source_rev)
) STRICT;
-- 方法分享
CREATE TABLE "memory_share" (
  share_id TEXT,
  from_id TEXT NOT NULL,
  from_rev INTEGER NOT NULL CHECK(from_rev>0),
  to_id TEXT NOT NULL,
  to_rev INTEGER NOT NULL CHECK(to_rev>0),
  decision_id TEXT NOT NULL,
  scope_rev INTEGER NOT NULL CHECK(scope_rev>0),
  digest TEXT NOT NULL,
  expires_at INTEGER NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('active','revoked')),
  PRIMARY KEY(share_id),
  CHECK(from_id<>to_id),
  UNIQUE(to_id,to_rev),
  UNIQUE(decision_id),
  FOREIGN KEY(from_id,from_rev) REFERENCES "memory"(memory_id,revision),
  FOREIGN KEY(to_id,to_rev,scope_rev) REFERENCES "memory_scope"(memory_id,revision,scope_rev),
  FOREIGN KEY(decision_id) REFERENCES "decision"(decision_id)
) STRICT;
-- 派生关系
CREATE TABLE "memory_dependency" (
  memory_id TEXT,
  revision INTEGER CHECK(revision>0),
  parent_id TEXT,
  parent_rev INTEGER CHECK(parent_rev>0),
  share_id TEXT,
  PRIMARY KEY(memory_id,revision,parent_id,parent_rev),
  CHECK(memory_id<>parent_id),
  FOREIGN KEY(memory_id,revision) REFERENCES "memory"(memory_id,revision),
  FOREIGN KEY(parent_id,parent_rev) REFERENCES "memory"(memory_id,revision),
  FOREIGN KEY(share_id) REFERENCES "memory_share"(share_id)
) STRICT;
-- 检索进度
CREATE TABLE "memory_index" (
  scope TEXT,
  generation INTEGER CHECK(generation>0),
  source_seq INTEGER NOT NULL CHECK(source_seq>=0),
  applied_seq INTEGER NOT NULL CHECK(applied_seq>=0),
  policy_rev INTEGER NOT NULL CHECK(policy_rev>0),
  state TEXT NOT NULL CHECK(state IN ('building','current','failed')),
  error TEXT,
  PRIMARY KEY(scope,generation),
  CHECK(applied_seq<=source_seq),
  FOREIGN KEY(scope,policy_rev) REFERENCES "memory_policy"(scope,policy_rev)
) STRICT;
-- 检索词与来源
CREATE TABLE "memory_term" (
  scope TEXT,
  generation INTEGER CHECK(generation>0),
  term TEXT,
  source_id TEXT,
  source_rev INTEGER CHECK(source_rev>0),
  weight INTEGER NOT NULL CHECK(weight>=0),
  PRIMARY KEY(scope,generation,term,source_id,source_rev),
  FOREIGN KEY(scope,generation) REFERENCES "memory_index"(scope,generation),
  FOREIGN KEY(scope,source_id,source_rev) REFERENCES "memory_source"(scope,source_id,source_rev)
) STRICT;
-- 遗忘投影
CREATE TABLE "forget" (
  instance_id TEXT,
  epoch INTEGER CHECK(epoch>0),
  item_id TEXT,
  scope TEXT NOT NULL,
  target_kind TEXT NOT NULL CHECK(target_kind IN ('source','memory')),
  target_ref TEXT NOT NULL,
  source_range TEXT,
  actor_id TEXT NOT NULL,
  requested_at INTEGER NOT NULL,
  purge_state TEXT NOT NULL,
  receipt_id TEXT NOT NULL,
  match_ref TEXT,
  source_seq INTEGER NOT NULL CHECK(source_seq>=0),
  PRIMARY KEY(instance_id,epoch,item_id),
  FOREIGN KEY(instance_id) REFERENCES "root"(instance_id),
  FOREIGN KEY(scope) REFERENCES "memory_partition"(scope)
) STRICT;
-- 交接简报
CREATE TABLE "brief" (
  brief_id TEXT,
  project_id TEXT NOT NULL,
  bot_id TEXT,
  bot_rev INTEGER CHECK(bot_rev>0),
  goal_id TEXT,
  goal_rev INTEGER CHECK(goal_rev>0),
  scope_rev INTEGER CHECK(scope_rev>0),
  length INTEGER NOT NULL CHECK(length>=0),
  PRIMARY KEY(brief_id),
  CHECK((goal_id IS NULL)=(goal_rev IS NULL)),
  CHECK((bot_id IS NULL)=(bot_rev IS NULL) AND (bot_id IS NULL)=(scope_rev IS NULL)),
  UNIQUE(project_id,brief_id),
  FOREIGN KEY(project_id) REFERENCES "project"(project_id),
  FOREIGN KEY(project_id,goal_id,goal_rev) REFERENCES "goal"(project_id,goal_id,revision),
  FOREIGN KEY(project_id,bot_id,scope_rev,bot_rev) REFERENCES "bot_project"(project_id,bot_id,scope_rev,bot_rev)
) STRICT;
-- 使用记录
CREATE TABLE "memory_use" (
  receipt_id TEXT,
  ordinal INTEGER CHECK(ordinal>0),
  project_id TEXT NOT NULL,
  bot_id TEXT,
  binding_rev INTEGER CHECK(binding_rev>0),
  scope TEXT NOT NULL,
  scope_rev INTEGER CHECK(scope_rev>0),
  policy_rev INTEGER NOT NULL CHECK(policy_rev>0),
  memory_id TEXT,
  revision INTEGER CHECK(revision>0),
  source_id TEXT,
  source_rev INTEGER CHECK(source_rev>0),
  brief_id TEXT,
  purpose TEXT NOT NULL,
  result TEXT NOT NULL,
  reason TEXT NOT NULL,
  PRIMARY KEY(receipt_id,ordinal),
  CHECK((bot_id IS NULL)=(binding_rev IS NULL)),
  CHECK((memory_id IS NULL)=(revision IS NULL) AND (memory_id IS NULL)=(scope_rev IS NULL)),
  CHECK((source_id IS NULL)=(source_rev IS NULL)),
  CHECK(memory_id IS NOT NULL OR source_id IS NOT NULL),
  UNIQUE(project_id,receipt_id,ordinal),
  FOREIGN KEY(receipt_id) REFERENCES "request"(receipt_id),
  FOREIGN KEY(scope,policy_rev) REFERENCES "memory_policy"(scope,policy_rev),
  FOREIGN KEY(scope,memory_id,revision,scope_rev) REFERENCES "memory_scope"(scope,memory_id,revision,scope_rev),
  FOREIGN KEY(scope,project_id) REFERENCES "memory_partition"(scope,project_id),
  FOREIGN KEY(scope,source_id,source_rev) REFERENCES "memory_source"(scope,source_id,source_rev),
  FOREIGN KEY(project_id,bot_id,binding_rev) REFERENCES "bot_project"(project_id,bot_id,scope_rev),
  FOREIGN KEY(project_id,brief_id) REFERENCES "brief"(project_id,brief_id)
) STRICT;
-- 简报引用
CREATE TABLE "brief_item" (
  brief_id TEXT,
  ordinal INTEGER CHECK(ordinal>0),
  project_id TEXT NOT NULL,
  receipt_id TEXT NOT NULL,
  use_no INTEGER NOT NULL CHECK(use_no>0),
  PRIMARY KEY(brief_id,ordinal),
  FOREIGN KEY(project_id,brief_id) REFERENCES "brief"(project_id,brief_id),
  FOREIGN KEY(project_id,receipt_id,use_no) REFERENCES "memory_use"(project_id,receipt_id,ordinal)
) STRICT;
-- 上下文引用
CREATE TABLE "context_use" (
  project_id TEXT NOT NULL,
  session_id TEXT,
  context_rev INTEGER CHECK(context_rev>0),
  receipt_id TEXT,
  ordinal INTEGER CHECK(ordinal>0),
  turn_id TEXT NOT NULL,
  intent_id TEXT NOT NULL,
  state TEXT NOT NULL,
  PRIMARY KEY(session_id,context_rev,receipt_id,ordinal),
  FOREIGN KEY(project_id,session_id,turn_id) REFERENCES "turn"(project_id,session_id,turn_id),
  FOREIGN KEY(project_id,receipt_id,ordinal) REFERENCES "memory_use"(project_id,receipt_id,ordinal),
  FOREIGN KEY(intent_id) REFERENCES "intent"(intent_id)
) STRICT;
-- 经验反馈
CREATE TABLE "feedback" (
  feedback_id TEXT,
  verification_id TEXT,
  correction TEXT,
  kind TEXT NOT NULL,
  evidence_id TEXT NOT NULL,
  memory_id TEXT,
  revision INTEGER CHECK(revision>0),
  PRIMARY KEY(feedback_id),
  CHECK((memory_id IS NULL)=(revision IS NULL)),
  FOREIGN KEY(verification_id) REFERENCES "verification"(verification_id),
  FOREIGN KEY(evidence_id) REFERENCES "blob"(blob_id),
  FOREIGN KEY(memory_id,revision) REFERENCES "memory"(memory_id,revision)
) STRICT;
-- 整理批次
CREATE TABLE "tidy" (
  scope TEXT,
  batch_id TEXT,
  watermark INTEGER NOT NULL CHECK(watermark>=0),
  through_seq INTEGER NOT NULL CHECK(through_seq>0),
  policy_rev INTEGER NOT NULL CHECK(policy_rev>0),
  claim_rev INTEGER NOT NULL CHECK(claim_rev>0),
  usage_id TEXT,
  state TEXT NOT NULL CHECK(state IN ('claimed','unknown','applied','failed')),
  PRIMARY KEY(scope,batch_id),
  CHECK(through_seq > watermark),
  UNIQUE(scope,watermark,through_seq),
  FOREIGN KEY(scope,policy_rev) REFERENCES "memory_policy"(scope,policy_rev),
  FOREIGN KEY(usage_id) REFERENCES "usage"(usage_id)
) STRICT;
CREATE TRIGGER ck_control_1 BEFORE UPDATE ON "control"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_control_2 BEFORE DELETE ON "control"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_control_3 BEFORE INSERT ON "control"
WHEN NEW.control_rev<=coalesce((SELECT max(control_rev) FROM control WHERE project_id=NEW.project_id),0)
BEGIN SELECT RAISE(ABORT,'控制修订未前进'); END;
CREATE INDEX ix_intent_1 ON "intent"(outcome) WHERE outcome IN ('pending','unknown');
CREATE TRIGGER ck_event_1 BEFORE INSERT ON "event"
WHEN NEW.seq<>(SELECT coalesce(max(seq),0)+1 FROM event WHERE instance_id=NEW.instance_id AND scope_kind=NEW.scope_kind AND scope_id=NEW.scope_id)
BEGIN SELECT RAISE(ABORT,'事件序号不连续'); END;
CREATE INDEX ix_outbox_1 ON "outbox"(internal_consumer,next_at) WHERE state='pending';
CREATE TRIGGER ck_bot_revision_1 BEFORE UPDATE ON "bot_revision"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_bot_revision_2 BEFORE DELETE ON "bot_revision"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE UNIQUE INDEX ix_bot_project_1 ON "bot_project"(project_id,bot_id) WHERE state='active';
CREATE TRIGGER ck_bot_project_2 BEFORE UPDATE ON "bot_project"
WHEN OLD.state<>'active' OR NEW.state<>'retired' OR (OLD.project_id,OLD.bot_id,OLD.scope_rev,OLD.bot_rev,OLD.purpose,OLD.expires_at) IS NOT (NEW.project_id,NEW.bot_id,NEW.scope_rev,NEW.bot_rev,NEW.purpose,NEW.expires_at)
BEGIN SELECT RAISE(ABORT,'绑定只能退役，修改需新版本'); END;
CREATE TRIGGER ck_bot_control_1 BEFORE UPDATE ON "bot_control"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_bot_control_2 BEFORE DELETE ON "bot_control"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_bot_control_3 BEFORE INSERT ON "bot_control"
WHEN NEW.control_rev<=coalesce((SELECT max(control_rev) FROM bot_control WHERE project_id=NEW.project_id AND bot_id=NEW.bot_id AND scope_rev=NEW.scope_rev),0)
BEGIN SELECT RAISE(ABORT,'暂停版本未前进'); END;
CREATE VIEW live_bot_context AS
 SELECT x.* FROM bot_context x JOIN bot_control c USING(project_id,bot_id,scope_rev,control_rev)
 JOIN bot_project p USING(project_id,bot_id,scope_rev) JOIN bot b USING(bot_id)
 WHERE c.paused=0 AND b.state='enabled' AND b.head_rev=p.bot_rev AND p.state='active'
 AND (p.expires_at IS NULL OR p.expires_at>CAST(unixepoch('subsec')*1000 AS INTEGER))
 AND NOT EXISTS(SELECT 1 FROM bot_control n WHERE n.project_id=x.project_id AND n.bot_id=x.bot_id AND n.scope_rev=x.scope_rev AND n.control_rev>x.control_rev);
CREATE INDEX ix_task_1 ON "task"(project_id,status,priority,display_no);
CREATE TRIGGER ck_task_2 BEFORE UPDATE ON "task"
WHEN NEW.status='delivered' AND NOT EXISTS(SELECT 1 FROM delivery d JOIN candidate c USING(project_id,candidate_id) JOIN attempt a USING(project_id,attempt_id)
 WHERE a.project_id=NEW.project_id AND a.task_id=NEW.task_id AND a.revision=NEW.head_rev)
BEGIN SELECT RAISE(ABORT,'未登记交付'); END;
CREATE TRIGGER ck_task_3 BEFORE INSERT ON "task"
WHEN NEW.status='delivered'
BEGIN SELECT RAISE(ABORT,'不能直接创建设为已交付的任务'); END;
CREATE TRIGGER ck_revision_1 BEFORE UPDATE ON "revision"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_revision_2 BEFORE DELETE ON "revision"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE UNIQUE INDEX ix_bot_role_1 ON "bot_role"(project_id,task_id,revision) WHERE state='active' AND role='lead';
CREATE UNIQUE INDEX ix_bot_role_2 ON "bot_role"(project_id,task_id,revision,bot_id) WHERE state='active';
CREATE INDEX ix_dependency_1 ON "dependency"(project_id,prerequisite_id,task_id);
CREATE TRIGGER ck_dependency_2 BEFORE UPDATE OF project_id,task_id,prerequisite_id ON "dependency"
WHEN 1
BEGIN SELECT RAISE(ABORT,'依赖换边须删除后新增'); END;
CREATE TRIGGER ck_dependency_3 BEFORE INSERT ON "dependency"
WHEN EXISTS(WITH RECURSIVE up(id) AS (
 SELECT NEW.prerequisite_id UNION SELECT d.prerequisite_id FROM dependency d JOIN up ON up.id=d.task_id WHERE d.project_id=NEW.project_id
) SELECT 1 FROM up WHERE id=NEW.task_id)
BEGIN SELECT RAISE(ABORT,'依赖成环'); END;
CREATE UNIQUE INDEX ix_proposal_1 ON "proposal"(project_id,finding_id) WHERE consumed_at IS NOT NULL;
CREATE TRIGGER ck_proposal_2 BEFORE UPDATE ON "proposal"
WHEN OLD.consumed_at IS NOT NULL
BEGIN SELECT RAISE(ABORT,'提案已消费'); END;
CREATE TRIGGER ck_proposal_3 BEFORE UPDATE ON "proposal"
WHEN NEW.consumed_at IS NOT NULL AND NOT (
 EXISTS(SELECT 1 FROM decision_use u WHERE u.project_id=NEW.project_id AND u.decision_id=NEW.decision_id AND u.action='adopt' AND u.target_digest=NEW.proposal_id)
 OR EXISTS(SELECT 1 FROM "grant" g JOIN decision d USING(decision_id,project_id)
 WHERE g.grant_id=NEW.grant_id AND g.project_id=NEW.project_id AND g.action='adopt' AND g.revoked_at IS NULL AND d.revoked_at IS NULL AND d.action='grant'
 AND g.expires_at>CAST(unixepoch('subsec')*1000 AS INTEGER) AND g.target=NEW.proposal_id AND
 (g.subject_actor=NEW.adopter OR (g.bot_id=NEW.bot_id AND g.scope_rev=NEW.scope_rev AND EXISTS(SELECT 1 FROM live_bot_context l WHERE l.project_id=g.project_id AND l.bot_id=g.bot_id AND l.scope_rev=g.scope_rev)))) )
BEGIN SELECT RAISE(ABORT,'提案缺少有效采用依据'); END;
CREATE TRIGGER ck_proposal_4 BEFORE INSERT ON "proposal"
WHEN NEW.consumed_at IS NOT NULL
BEGIN SELECT RAISE(ABORT,'提案须先登记'); END;
CREATE UNIQUE INDEX ix_attempt_1 ON "attempt"(project_id,task_id) WHERE state<>'closed';
CREATE TRIGGER ck_attempt_2 BEFORE INSERT ON "attempt"
WHEN NOT EXISTS(SELECT 1 FROM control c JOIN task t USING(project_id) WHERE c.project_id=NEW.project_id AND c.control_rev=NEW.control_rev AND c.paused=0 AND (c.pilot_enabled=1 OR NEW.mode='manual') AND t.task_id=NEW.task_id AND t.head_rev=NEW.revision AND t.status='ready' AND NOT EXISTS(SELECT 1 FROM control n WHERE n.project_id=c.project_id AND n.control_rev>c.control_rev))
BEGIN SELECT RAISE(ABORT,'停派、任务不可用或代次已过期'); END;
CREATE TRIGGER ck_attempt_3 BEFORE INSERT ON "attempt"
WHEN NEW.bot_ctl_ref IS NOT NULL AND NOT EXISTS(SELECT 1 FROM live_bot_context WHERE project_id=NEW.project_id AND bot_ctl_ref=NEW.bot_ctl_ref)
BEGIN SELECT RAISE(ABORT,'指定 Bot 不可用'); END;
CREATE TRIGGER ck_attempt_4 BEFORE UPDATE OF writer_epoch ON "attempt"
WHEN NEW.writer_epoch<>OLD.writer_epoch+1 OR EXISTS(SELECT 1 FROM lease WHERE attempt_id=OLD.attempt_id AND revoked_at IS NULL)
BEGIN SELECT RAISE(ABORT,'交还前先撤销旧写者'); END;
CREATE TRIGGER ck_attempt_5 BEFORE UPDATE OF state ON "attempt"
WHEN OLD.state='closed' OR (NEW.state='closed' AND EXISTS(SELECT 1 FROM lease WHERE attempt_id=OLD.attempt_id AND revoked_at IS NULL))
BEGIN SELECT RAISE(ABORT,'执行已关闭或仍有写者'); END;
CREATE UNIQUE INDEX ix_lease_1 ON "lease"(attempt_id) WHERE revoked_at IS NULL;
CREATE TRIGGER ck_lease_2 BEFORE INSERT ON "lease"
WHEN NOT EXISTS(SELECT 1 FROM attempt WHERE attempt_id=NEW.attempt_id AND writer_epoch=NEW.writer_epoch AND state NOT IN('closed','isolated'))
BEGIN SELECT RAISE(ABORT,'代次已失效'); END;
CREATE TRIGGER ck_lease_3 BEFORE UPDATE ON "lease"
WHEN OLD.revoked_at IS NOT NULL OR (OLD.project_id,OLD.lease_id,OLD.attempt_id,OLD.writer_epoch,OLD.holder,OLD.scope) IS NOT (NEW.project_id,NEW.lease_id,NEW.attempt_id,NEW.writer_epoch,NEW.holder,NEW.scope)
BEGIN SELECT RAISE(ABORT,'禁止复活或转移旧租约'); END;
CREATE UNIQUE INDEX ix_workspace_1 ON "workspace"(path_key) WHERE state<>'released';
CREATE INDEX ix_reservation_1 ON "reservation"(volume,expires_at);
CREATE INDEX ix_retry_1 ON "retry"(state,due_at);
CREATE TRIGGER ck_candidate_1 BEFORE UPDATE ON "candidate"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_candidate_2 BEFORE DELETE ON "candidate"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_decision_1 BEFORE UPDATE ON "decision"
WHEN OLD.revoked_at IS NOT NULL OR NEW.revoked_at IS NULL OR (NEW.decision_id,NEW.actor_id,NEW.project_id,NEW.action,NEW.target_digest,NEW.candidate_id,NEW.attempt_id,NEW.control_rev,NEW.bot_ctl_ref,NEW.writer_epoch,NEW.expiry,NEW.uses) IS NOT (OLD.decision_id,OLD.actor_id,OLD.project_id,OLD.action,OLD.target_digest,OLD.candidate_id,OLD.attempt_id,OLD.control_rev,OLD.bot_ctl_ref,OLD.writer_epoch,OLD.expiry,OLD.uses)
BEGIN SELECT RAISE(ABORT,'决定只允许撤销'); END;
CREATE TRIGGER ck_decision_use_1 BEFORE INSERT ON "decision_use"
WHEN NOT EXISTS(SELECT 1 FROM decision d WHERE d.decision_id=NEW.decision_id AND d.project_id=NEW.project_id
 AND d.action=NEW.action AND d.candidate_id IS NEW.candidate_id AND d.target_digest=NEW.target_digest AND d.expiry>CAST(unixepoch('subsec')*1000 AS INTEGER)
 AND d.revoked_at IS NULL AND NEW.use_no<=d.uses AND NEW.used_at<d.expiry
 AND (d.control_rev IS NULL OR EXISTS(SELECT 1 FROM control c WHERE c.project_id=d.project_id AND c.control_rev=d.control_rev AND c.paused=0 AND c.control_rev=(SELECT max(control_rev) FROM control WHERE project_id=d.project_id)))
 AND (d.bot_ctl_ref IS NULL OR EXISTS(SELECT 1 FROM live_bot_context WHERE project_id=d.project_id AND bot_ctl_ref=d.bot_ctl_ref))
 AND (d.attempt_id IS NULL OR EXISTS(SELECT 1 FROM attempt a JOIN lease l USING(project_id,attempt_id,writer_epoch)
 WHERE a.attempt_id=d.attempt_id AND a.project_id=d.project_id AND a.writer_epoch=d.writer_epoch AND a.bot_ctl_ref IS d.bot_ctl_ref AND a.state NOT IN ('closed','isolated') AND l.revoked_at IS NULL AND l.expires_at>CAST(unixepoch('subsec')*1000 AS INTEGER))))
BEGIN SELECT RAISE(ABORT,'决定与当前动作不符、已撤回或代次失效'); END;
CREATE TRIGGER ck_decision_use_2 BEFORE UPDATE ON "decision_use"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_decision_use_3 BEFORE DELETE ON "decision_use"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_decision_use_4 BEFORE INSERT ON "decision_use"
WHEN NOT EXISTS(SELECT 1 FROM request q WHERE q.receipt_id=NEW.receipt_id AND q.scope=NEW.project_id)
BEGIN SELECT RAISE(ABORT,'收据项目与消费不符'); END;
CREATE TRIGGER ck_review_1 BEFORE INSERT ON "review"
WHEN NEW.verdict<>'running' OR NEW.covered<>0
BEGIN SELECT RAISE(ABORT,'复核须先登记，再保存进度'); END;
CREATE TRIGGER ck_review_2 BEFORE DELETE ON "review"
WHEN 1
BEGIN SELECT RAISE(ABORT,'保留复核历史'); END;
CREATE TRIGGER ck_review_3 BEFORE UPDATE ON "review"
WHEN OLD.verdict<>'running' OR NEW.verdict='running' OR
 (OLD.review_id,OLD.project_id,OLD.candidate_id,OLD.reviewer,OLD.binding_id,OLD.page_count)
 IS NOT (NEW.review_id,NEW.project_id,NEW.candidate_id,NEW.reviewer,NEW.binding_id,NEW.page_count)
 OR (NEW.verdict='incomplete')<>(NEW.covered=0)
 OR (NEW.covered=1 AND (NEW.model_proof IS NULL OR NEW.page_count<>(SELECT count(*) FROM review_step WHERE review_id=OLD.review_id)))
BEGIN SELECT RAISE(ABORT,'复核身份或进度不符，定稿后不得修改'); END;
CREATE TRIGGER ck_review_4 BEFORE UPDATE ON "review"
WHEN NEW.covered=1 AND NOT EXISTS(SELECT 1 FROM candidate c JOIN attempt a USING(project_id,attempt_id) JOIN model m ON m.binding_id=NEW.binding_id WHERE c.candidate_id=NEW.candidate_id AND m.role='review' AND m.binding_id<>a.binding_id AND length(trim(m.actual))>0 AND length(trim(NEW.model_proof))>0)
BEGIN SELECT RAISE(ABORT,'缺独立复核模型记录'); END;
CREATE TRIGGER ck_review_issue_1 BEFORE INSERT ON "review_issue"
WHEN NOT EXISTS(SELECT 1 FROM review WHERE review_id=NEW.review_id AND verdict='running')
BEGIN SELECT RAISE(ABORT,'复核已结束'); END;
CREATE TRIGGER ck_review_issue_2 BEFORE UPDATE ON "review_issue"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_review_issue_3 BEFORE DELETE ON "review_issue"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_review_step_1 BEFORE INSERT ON "review_step"
WHEN NOT EXISTS(SELECT 1 FROM review WHERE review_id=NEW.review_id AND verdict='running' AND NEW.ordinal<=page_count)
 OR length(trim(NEW.covered_ref))=0
BEGIN SELECT RAISE(ABORT,'复核阶段、页码或依据不符'); END;
CREATE TRIGGER ck_review_step_2 BEFORE UPDATE ON "review_step"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_review_step_3 BEFORE DELETE ON "review_step"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_test_1 BEFORE INSERT ON "test"
WHEN NOT EXISTS(SELECT 1 FROM review r WHERE r.review_id=NEW.review_id AND r.candidate_id=NEW.candidate_id AND r.covered=1
 AND (r.verdict='pass' OR (r.verdict='owner' AND EXISTS(SELECT 1 FROM decision_use u WHERE u.decision_id=NEW.permit_id AND u.action='test' AND u.candidate_id=NEW.candidate_id))))
BEGIN SELECT RAISE(ABORT,'复核缺证、拒绝或未单独允许测试'); END;
CREATE TRIGGER ck_test_2 BEFORE UPDATE ON "test"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_test_3 BEFORE DELETE ON "test"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE UNIQUE INDEX ix_test_4 ON "test"(permit_id) WHERE permit_id IS NOT NULL;
CREATE TRIGGER ck_merge_fact_1 BEFORE UPDATE ON "merge_fact"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_merge_fact_2 BEFORE DELETE ON "merge_fact"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_merge_fact_3 BEFORE INSERT ON "merge_fact"
WHEN NOT EXISTS(SELECT 1 FROM intent i JOIN candidate c ON c.candidate_id=i.target WHERE i.intent_id=NEW.intent_id AND i.action='merge' AND i.target=NEW.candidate_id AND i.outcome='done'
 AND i.expected_state=c.base_ref AND (NEW.decision_id IS NULL OR EXISTS(SELECT 1 FROM decision_use u WHERE u.decision_id=NEW.decision_id AND u.receipt_id=i.receipt_id AND u.action='merge' AND u.candidate_id=i.target)))
BEGIN SELECT RAISE(ABORT,'合入事实与意图不匹配'); END;
CREATE TRIGGER ck_delivery_1 BEFORE INSERT ON "delivery"
WHEN NOT EXISTS(SELECT 1 FROM candidate c JOIN merge_fact m USING(project_id,candidate_id) JOIN test t USING(project_id,candidate_id)
 JOIN review r USING(project_id,candidate_id,review_id)
 WHERE c.candidate_id=NEW.candidate_id AND m.actual_ref=NEW.actual_ref AND t.test_id=NEW.test_id AND t.result='pass'
 AND ((c.protected=0 AND r.verdict='pass') OR
 (EXISTS(SELECT 1 FROM decision_use WHERE action='merge' AND decision_id=m.decision_id AND candidate_id=c.candidate_id)
 AND EXISTS(SELECT 1 FROM decision_use WHERE action='accept' AND decision_id=NEW.decision_id AND candidate_id=c.candidate_id AND receipt_id=NEW.receipt_id))))
BEGIN SELECT RAISE(ABORT,'缺少同候选测试、合入事实或独立签收依据'); END;
CREATE TRIGGER ck_delivery_2 BEFORE UPDATE ON "delivery"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_delivery_3 BEFORE DELETE ON "delivery"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE INDEX ix_signal_1 ON "signal"(project_id,observed_at);
CREATE UNIQUE INDEX ix_finding_1 ON "finding"(project_id,fingerprint) WHERE status='open';
CREATE INDEX ix_trace_1 ON "trace"(began);
CREATE INDEX ix_schedule_1 ON "schedule"(state,due);
CREATE INDEX ix_schedule_2 ON "schedule"(project_id,bot_id,state);
CREATE INDEX ix_usage_1 ON "usage"(project_id,plan_id,window_id);
CREATE INDEX ix_message_1 ON "message"(target_id,delivery_state);
CREATE TRIGGER ck_message_2 BEFORE UPDATE OF delivery_state ON "message"
WHEN OLD.delivery_state<>NEW.delivery_state AND NOT (
 (OLD.delivery_state='queued' AND NEW.delivery_state IN ('sending','cancelled')) OR
 (OLD.delivery_state='sending' AND NEW.delivery_state IN ('unknown','accepted')) OR
 (OLD.delivery_state='unknown' AND NEW.delivery_state='accepted') OR
 (OLD.delivery_state='unknown' AND NEW.delivery_state='queued' AND NEW.negative_proof IS NOT NULL) OR
 (OLD.delivery_state='accepted' AND NEW.delivery_state='completed'))
BEGIN SELECT RAISE(ABORT,'消息状态跳转缺少依据'); END;
CREATE TRIGGER ck_message_3 BEFORE UPDATE ON "message"
WHEN (NEW.target_id,NEW.request_id,NEW.message_id,NEW.project_id,NEW.receipt_id) IS NOT (OLD.target_id,OLD.request_id,OLD.message_id,OLD.project_id,OLD.receipt_id)
 OR ((NEW.recall_mode,NEW.body_ref,NEW.revision) IS NOT (OLD.recall_mode,OLD.body_ref,OLD.revision) AND (OLD.delivery_state<>'queued' OR NEW.revision<>OLD.revision+1))
 OR (NEW.delivery_state IN ('sending','unknown') AND NEW.negative_proof IS NOT NULL)
BEGIN SELECT RAISE(ABORT,'原目标、请求与在途修订不可替换，重发须清空旧证据'); END;
CREATE INDEX ix_message_4 ON "message"(turn_id);
CREATE TRIGGER ck_message_part_1 BEFORE INSERT ON "message_part"
WHEN NOT EXISTS(SELECT 1 FROM message m WHERE m.message_id=NEW.message_id AND m.project_id=NEW.project_id AND m.revision=NEW.revision AND m.delivery_state='queued')
BEGIN SELECT RAISE(ABORT,'附件仅可随当前排队修订提交'); END;
CREATE TRIGGER ck_message_part_2 BEFORE UPDATE ON "message_part"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_message_part_3 BEFORE DELETE ON "message_part"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE VIEW readable_partition AS
 SELECT p.*,k.policy_rev,k.capture,k.recall FROM memory_partition p
 JOIN memory_gate g USING(instance_id) JOIN memory_policy k USING(scope)
 WHERE g.state='ready' AND k.policy_rev=(SELECT max(policy_rev) FROM memory_policy WHERE scope=p.scope)
 AND (p.bot_id IS NULL OR EXISTS(SELECT 1 FROM bot_project b JOIN bot x USING(bot_id)
 WHERE b.project_id=p.project_id AND b.bot_id=p.bot_id AND b.scope_rev=p.binding_rev AND b.state='active'
 AND x.state='enabled' AND x.head_rev=b.bot_rev AND (b.expires_at IS NULL OR b.expires_at>CAST(unixepoch('subsec')*1000 AS INTEGER))));
CREATE TRIGGER ck_memory_gate_2 BEFORE UPDATE ON "memory_gate"
WHEN NEW.lineage<>OLD.lineage OR NEW.applied_epoch<OLD.applied_epoch OR (NEW.state='ready' AND OLD.state NOT IN('rebuilding','ready')) OR OLD.state='abandoned'
BEGIN SELECT RAISE(ABORT,'恢复进度不可回退，弃用需新建数据根'); END;
CREATE TRIGGER ck_memory_gate_3 BEFORE INSERT ON "memory_gate"
WHEN NEW.state<>'isolated' OR NEW.lineage IS NOT (SELECT lineage FROM root WHERE instance_id=NEW.instance_id)
BEGIN SELECT RAISE(ABORT,'新打开的根必须先隔离'); END;
CREATE TRIGGER ck_memory_gate_4 BEFORE UPDATE ON "memory_gate"
WHEN NEW.instance_id<>OLD.instance_id OR NOT (
 NEW.state IN ('isolated','abandoned') OR (OLD.state='isolated' AND NEW.state='checking')
 OR (OLD.state='checking' AND NEW.state='rebuilding') OR (OLD.state='rebuilding' AND NEW.state='ready')
 OR OLD.state=NEW.state)
BEGIN SELECT RAISE(ABORT,'恢复必须按阶段核对'); END;
CREATE TRIGGER ck_memory_gate_5 BEFORE DELETE ON "memory_gate"
WHEN 1
BEGIN SELECT RAISE(ABORT,'禁止删除隔离标记'); END;
CREATE TRIGGER ck_memory_partition_1 BEFORE UPDATE ON "memory_partition"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_memory_partition_2 BEFORE DELETE ON "memory_partition"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_memory_policy_1 BEFORE UPDATE ON "memory_policy"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_memory_policy_2 BEFORE DELETE ON "memory_policy"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_capture_span_1 BEFORE INSERT ON "capture_span"
WHEN EXISTS(SELECT 1 FROM capture_span s WHERE s.scope=NEW.scope AND (NEW.end_seq IS NULL OR s.start_seq<NEW.end_seq) AND (s.end_seq IS NULL OR NEW.start_seq<s.end_seq)) OR NOT EXISTS(SELECT 1 FROM memory_policy WHERE scope=NEW.scope AND policy_rev=NEW.policy_rev AND capture=NEW.enabled)
BEGIN SELECT RAISE(ABORT,'收录区间重叠或策略不符'); END;
CREATE TRIGGER ck_capture_span_2 BEFORE UPDATE ON "capture_span"
WHEN OLD.end_seq IS NOT NULL OR NEW.end_seq IS NULL OR (NEW.scope,NEW.start_seq,NEW.policy_rev,NEW.enabled) IS NOT (OLD.scope,OLD.start_seq,OLD.policy_rev,OLD.enabled)
BEGIN SELECT RAISE(ABORT,'仅可关闭未结束区间'); END;
CREATE TRIGGER ck_memory_source_1 BEFORE INSERT ON "memory_source"
WHEN NOT EXISTS(SELECT 1 FROM capture_span s JOIN readable_partition p USING(scope)
 WHERE s.scope=NEW.scope AND s.start_seq=NEW.start_seq AND s.enabled=1 AND p.capture=1
 AND s.start_seq<=NEW.source_seq AND (s.end_seq IS NULL OR NEW.source_seq<s.end_seq))
 OR EXISTS(SELECT 1 FROM "forget" WHERE scope=NEW.scope AND ((target_kind='source' AND target_ref=NEW.source_id) OR source_seq>=NEW.source_seq))
BEGIN SELECT RAISE(ABORT,'收录无权、已遗忘或旧来源迟到'); END;
CREATE TRIGGER ck_memory_source_2 BEFORE UPDATE ON "memory_source"
WHEN OLD.state<>'valid' OR NEW.state<>'withdrawn'
BEGIN SELECT RAISE(ABORT,'来源变更必须另立修订'); END;
CREATE VIEW current_source AS
 SELECT s.* FROM memory_source s JOIN readable_partition p USING(scope)
 WHERE p.recall=1 AND s.state='valid'
 AND NOT EXISTS(SELECT 1 FROM memory_source n WHERE n.scope=s.scope AND n.source_id=s.source_id AND n.source_rev>s.source_rev)
 AND NOT EXISTS(SELECT 1 FROM "forget" f WHERE f.scope=s.scope AND f.target_kind='source' AND f.target_ref=s.source_id);
CREATE TRIGGER ck_memory_source_4 BEFORE INSERT ON "memory_source"
WHEN (NEW.author_kind='model' AND NEW.turn_id IS NULL)
 OR (NEW.turn_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM turn t JOIN session x USING(project_id,session_id)
 JOIN memory_partition p ON p.project_id=t.project_id WHERE t.turn_id=NEW.turn_id AND p.scope=NEW.scope
 AND (NEW.binding_id IS NULL OR x.binding_id=NEW.binding_id)))
 OR (NEW.author_kind='owner' AND NOT EXISTS(SELECT 1 FROM actor a WHERE a.actor_id=NEW.actor_id AND a.verified_at IS NOT NULL AND a.origin='owner'))
BEGIN SELECT RAISE(ABORT,'来源项目、作者或模型凭据不符'); END;
CREATE UNIQUE INDEX ix_memory_1 ON "memory"(memory_id) WHERE state='active';
CREATE VIEW supported_memory AS
 SELECT m.memory_id,m.revision,v.scope,v.scope_rev,v.purpose,m.state,m.body_ref
 FROM memory m JOIN memory_scope v USING(memory_id,revision)
 JOIN readable_partition p USING(scope) JOIN blob b ON b.blob_id=m.body_ref AND b.project_id IS p.project_id AND (p.project_id IS NOT NULL OR p.owner_ref=b.owner_ref)
 WHERE p.recall=1 AND m.revoked_at IS NULL AND v.state='active'
 AND (v.grant_id IS NULL OR EXISTS(SELECT 1 FROM "grant" g WHERE g.grant_id=v.grant_id AND g.project_id=p.project_id AND g.revoked_at IS NULL AND g.expires_at>CAST(unixepoch('subsec')*1000 AS INTEGER)))
 AND (v.expires_at IS NULL OR v.expires_at>CAST(unixepoch('subsec')*1000 AS INTEGER)) AND (m.validity IS NULL OR m.validity>CAST(unixepoch('subsec')*1000 AS INTEGER))
 AND NOT EXISTS(SELECT 1 FROM "forget" f WHERE f.target_kind='memory' AND f.target_ref=m.memory_id)
 AND EXISTS(SELECT 1 FROM memory_link l JOIN current_source s USING(scope,source_id,source_rev)
 WHERE (l.scope,l.memory_id,l.revision,l.scope_rev)=(v.scope,m.memory_id,m.revision,v.scope_rev)
 AND l.relation='support' AND ((m.kind IN ('preference','decision') AND s.author_kind='owner') OR
 (m.kind IN ('fact','method') AND s.author_kind='test')))
 AND NOT EXISTS(SELECT 1 FROM memory_link l WHERE (l.scope,l.memory_id,l.revision,l.scope_rev)=(v.scope,m.memory_id,m.revision,v.scope_rev)
 AND l.required=1 AND NOT EXISTS (SELECT 1 FROM current_source s WHERE (s.scope,s.source_id,s.source_rev)=(l.scope,l.source_id,l.source_rev)));
CREATE VIEW current_memory AS
 WITH RECURSIVE blocked(id,rev) AS (
 SELECT memory_id,revision FROM memory m WHERE state<>'active' OR NOT EXISTS(
 SELECT 1 FROM supported_memory s WHERE s.memory_id=m.memory_id AND s.revision=m.revision)
 UNION SELECT to_id,to_rev FROM memory_share a WHERE state<>'active' OR expires_at<=CAST(unixepoch('subsec')*1000 AS INTEGER) OR NOT EXISTS(SELECT 1 FROM decision d WHERE d.decision_id=a.decision_id AND d.revoked_at IS NULL AND d.action='share' AND d.target_digest=a.digest)
 UNION SELECT d.memory_id,d.revision FROM memory_dependency d JOIN blocked b ON d.parent_id=b.id AND d.parent_rev=b.rev
 UNION SELECT a.to_id,a.to_rev FROM memory_share a JOIN blocked b ON a.from_id=b.id AND a.from_rev=b.rev
 ) SELECT s.* FROM supported_memory s WHERE s.state='active'
 AND NOT EXISTS(SELECT 1 FROM blocked b WHERE b.id=s.memory_id AND b.rev=s.revision);
CREATE TRIGGER ck_memory_3 BEFORE INSERT ON "memory"
WHEN NEW.state='active'
BEGIN SELECT RAISE(ABORT,'必须先登记范围与来源'); END;
CREATE TRIGGER ck_memory_4 BEFORE UPDATE ON "memory"
WHEN (NEW.memory_id,NEW.revision,NEW.kind) IS NOT (OLD.memory_id,OLD.revision,OLD.kind) OR
 (NEW.state='active' AND (OLD.state NOT IN('pending','disputed') OR NEW.body_ref IS NOT OLD.body_ref OR NOT EXISTS(SELECT 1 FROM supported_memory v WHERE v.memory_id=NEW.memory_id AND v.revision=NEW.revision)))
BEGIN SELECT RAISE(ABORT,'记忆不可原地修改或缺有效证据'); END;
CREATE TRIGGER ck_memory_5 BEFORE UPDATE ON "memory"
WHEN OLD.state='disabled' OR NEW.body_ref IS NOT OLD.body_ref OR (NEW.state='active' AND (NEW.validity IS NOT OLD.validity OR NEW.topic<>OLD.topic OR NEW.origin<>OLD.origin))
BEGIN SELECT RAISE(ABORT,'内容改变应另建修订'); END;
CREATE UNIQUE INDEX ix_memory_scope_1 ON "memory_scope"(memory_id,revision,scope,purpose) WHERE state='active';
CREATE TRIGGER ck_memory_scope_2 BEFORE INSERT ON "memory_scope"
WHEN EXISTS(SELECT 1 FROM memory_scope s WHERE s.memory_id=NEW.memory_id AND s.scope<>NEW.scope)
BEGIN SELECT RAISE(ABORT,'跨区请建立经批准的新副本'); END;
CREATE TRIGGER ck_memory_scope_3 BEFORE UPDATE ON "memory_scope"
WHEN OLD.state<>'active' OR NEW.state<>'revoked' OR
 (NEW.memory_id,NEW.revision,NEW.scope_rev,NEW.scope,NEW.purpose,NEW.grant_id,NEW.expires_at)
 IS NOT (OLD.memory_id,OLD.revision,OLD.scope_rev,OLD.scope,OLD.purpose,OLD.grant_id,OLD.expires_at)
BEGIN SELECT RAISE(ABORT,'范围修订只能撤回'); END;
CREATE TRIGGER ck_memory_scope_4 BEFORE DELETE ON "memory_scope"
WHEN 1
BEGIN SELECT RAISE(ABORT,'保留范围版本'); END;
CREATE INDEX ix_memory_link_1 ON "memory_link"(scope,source_id,source_rev);
CREATE TRIGGER ck_memory_link_2 BEFORE UPDATE ON "memory_link"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_memory_link_3 BEFORE DELETE ON "memory_link"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_memory_link_4 BEFORE INSERT ON "memory_link"
WHEN EXISTS(SELECT 1 FROM "forget" f WHERE (f.target_kind='memory' AND f.target_ref=NEW.memory_id) OR (f.scope=NEW.scope AND f.target_kind='source' AND f.target_ref=NEW.source_id))
BEGIN SELECT RAISE(ABORT,'拒绝已遗忘的关联'); END;
CREATE TRIGGER ck_memory_share_1 BEFORE INSERT ON "memory_share"
WHEN EXISTS(WITH RECURSIVE a(i,r) AS (
 SELECT NEW.from_id,NEW.from_rev UNION SELECT s.from_id,s.from_rev FROM memory_share s JOIN a ON s.to_id=a.i AND s.to_rev=a.r
 UNION SELECT d.parent_id,d.parent_rev FROM memory_dependency d JOIN a ON d.memory_id=a.i AND d.revision=a.r)
 SELECT 1 FROM a WHERE i=NEW.to_id AND r=NEW.to_rev)
BEGIN SELECT RAISE(ABORT,'方法分享成环'); END;
CREATE TRIGGER ck_memory_share_2 BEFORE UPDATE ON "memory_share"
WHEN OLD.state='revoked' OR NEW.state<>'revoked' OR (NEW.from_id,NEW.from_rev,NEW.to_id,NEW.to_rev) IS NOT (OLD.from_id,OLD.from_rev,OLD.to_id,OLD.to_rev)
BEGIN SELECT RAISE(ABORT,'分享只能撤回'); END;
CREATE TRIGGER ck_memory_share_3 BEFORE DELETE ON "memory_share"
WHEN 1
BEGIN SELECT RAISE(ABORT,'保留派生依据'); END;
CREATE INDEX ix_memory_share_4 ON "memory_share"(from_id,from_rev);
CREATE TRIGGER ck_memory_dependency_1 BEFORE INSERT ON "memory_dependency"
WHEN EXISTS(WITH RECURSIVE parent(id,r) AS (
 SELECT NEW.parent_id,NEW.parent_rev UNION SELECT d.parent_id,d.parent_rev FROM memory_dependency d JOIN parent p ON d.memory_id=p.id AND d.revision=p.r UNION SELECT s.from_id,s.from_rev FROM memory_share s JOIN parent p ON s.to_id=p.id AND s.to_rev=p.r
 ) SELECT 1 FROM parent WHERE id=NEW.memory_id AND r=NEW.revision)
BEGIN SELECT RAISE(ABORT,'记忆派生关系成环'); END;
CREATE TRIGGER ck_memory_dependency_2 BEFORE UPDATE ON "memory_dependency"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_memory_dependency_3 BEFORE DELETE ON "memory_dependency"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE INDEX ix_memory_dependency_4 ON "memory_dependency"(parent_id,parent_rev);
CREATE UNIQUE INDEX ix_memory_index_1 ON "memory_index"(scope) WHERE state='current';
CREATE TRIGGER ck_memory_term_1 BEFORE INSERT ON "memory_term"
WHEN NOT EXISTS(SELECT 1 FROM current_source WHERE scope=NEW.scope AND source_id=NEW.source_id AND source_rev=NEW.source_rev)
BEGIN SELECT RAISE(ABORT,'禁止写回失效索引'); END;
CREATE TRIGGER ck_memory_term_2 BEFORE UPDATE ON "memory_term"
WHEN 1
BEGIN SELECT RAISE(ABORT,'索引必须重建'); END;
CREATE INDEX ix_forget_1 ON "forget"(target_kind,target_ref,scope);
CREATE TRIGGER ck_forget_2 BEFORE DELETE ON "forget"
WHEN 1
BEGIN SELECT RAISE(ABORT,'禁用记录禁止删除'); END;
CREATE TRIGGER ck_forget_3 BEFORE UPDATE ON "forget"
WHEN (NEW.instance_id,NEW.epoch,NEW.item_id,NEW.scope,NEW.target_kind,NEW.target_ref,NEW.source_range,NEW.match_ref,NEW.source_seq) IS NOT (OLD.instance_id,OLD.epoch,OLD.item_id,OLD.scope,OLD.target_kind,OLD.target_ref,OLD.source_range,OLD.match_ref,OLD.source_seq)
BEGIN SELECT RAISE(ABORT,'只能更新清理进度'); END;
CREATE TRIGGER ck_forget_4 BEFORE DELETE ON "forget"
WHEN 1
BEGIN SELECT RAISE(ABORT,'禁止删除遗忘依据'); END;
CREATE INDEX ix_memory_use_1 ON "memory_use"(memory_id,revision);
CREATE INDEX ix_context_use_1 ON "context_use"(receipt_id,ordinal);
CREATE UNIQUE INDEX ix_tidy_1 ON "tidy"(scope) WHERE state IN ('claimed','unknown');
PRAGMA user_version=1;
COMMIT;
