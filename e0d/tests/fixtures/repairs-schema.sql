-- 第七、八版共有的旧库结构。保留迁移字段、外键和回执删除限制。
CREATE TABLE improvement_runs(
 id TEXT PRIMARY KEY, issue TEXT NOT NULL REFERENCES problems(id), stage TEXT NOT NULL,
 fix_group TEXT NOT NULL, fix_task TEXT NOT NULL, check_group TEXT NOT NULL, check_task TEXT NOT NULL, proposal TEXT NOT NULL
);
CREATE TABLE improvement_checks(
 receipt TEXT PRIMARY KEY REFERENCES events(id), run TEXT NOT NULL REFERENCES improvement_runs(id)
);
CREATE TRIGGER permanent_rerun BEFORE DELETE ON improvement_checks
 BEGIN SELECT RAISE(ABORT,'禁止删除回执'); END;
