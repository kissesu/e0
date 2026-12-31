-- 第七、八版均有这两张表。只取仍在处理的问题，供同一交接事务停任务、收群和写作废回执。
CREATE TEMP TABLE retired_repairs AS
 SELECT id,issue,stage,fix_task,check_task,fix_group,check_group,proposal
 FROM improvement_runs WHERE stage NOT IN ('failed','cancelled','reverted','superseded');

-- 自动许可用运行编号，已签许可用提议编号。旧表移除后，这些许可不能变成通用许可。
DELETE FROM release_permits WHERE proposal IN
 (SELECT id FROM improvement_runs UNION SELECT proposal FROM improvement_runs WHERE proposal<>'');
DROP TABLE improvement_checks;
DROP TABLE improvement_runs;
