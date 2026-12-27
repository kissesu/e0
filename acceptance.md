# e0 Next 验收记录

本机 macOS arm64。运行样本只在隔离目录生成，原型与正式数据不用于故障注入。命令在仓库根目录执行。单项测试中用替身的部分单列，不计入真实订阅调用。

## 第一步

### 1　内核

| 对象 | 实际命令 | 结果 |
|---|---|---|
| 本机连接与唯一写入 | `cd e0d && cargo test --test kernel -- --nocapture` 中的 handshake_and_single_writer | 第二把锁失败，五个错误握手字段均被拒绝，正确连接成功。套接字权限 0600，重新打开保留数据集 |
| 收件与证据 | 同上，atomic_inbox_media_and_log | 重复附件导致事务回滚，8 路相同请求只生成 1 条消息、1 项派发。异文同号被拒绝。改写和删除事件均失败，脱敏和大输出摘要通过 |
| 人类介入 | 同上，control_versions_and_downstream | 项目原始表达、两版目标和理解分开。过期修订被拒绝，收窄权限使旧尝试失效，停止传到第三层，终止后无法恢复 |
| 故障恢复 | 同上，restart_at_each_boundary_without_replay | 五个事务边界各留一项任务，关闭和重开数据库。未发出的重新排队，发出后无回执的为结果未知，已有结果只待交付，已完成的不再交付。停止后的迟到答复只留证据 |
| 持续跟进 | 同上，timer_sleep_duplicate_and_explicit_memory 与 watch_keeps_evidence_and_rejects_stale_results | 在隔离时钟推进 15 分钟后合并周期提醒。关注无变化时不派发，复核期间内容再次变化或撤销时不能提交旧结果 |

对暂存文件单独执行 `cargo test --locked --offline --quiet`，6 项通过。此处只证明内核的写入及恢复条件，进程中断和桌面重开在后续联调核对。
