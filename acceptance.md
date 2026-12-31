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

### 2　Codex 接入

- `codex --version` 返回 0.180.0。按本机 `codex app-server generate-ts --experimental` 生成定义，临时定义不随应用分发。
- `cd e0d && cargo test --test native --quiet` 通过离线协议用例，1 个真实用例默认跳过。已核对七档原值、工具不随档位减少、续接、压缩、删除、中断、身份变化、断线及回执。按本次暂存树复跑 `cargo test --locked --offline --quiet`，内核 6 项和协议 1 项通过。
- `cd e0d && cargo test --test native codex_live -- --ignored --nocapture` 首次实测仅完成第一轮和第二进程压缩。原生命令退出 0，能写自己的草稿、能读共享候选、不能写共享候选、不能读别人的私有文件。压缩前补发的旧用量事件被错误地当成新回合，已停止该测试并删除临时会话，磁盘残留 0。修复后用本机 CLI 和本地响应替身复验旧用量先于压缩开始的顺序。完整真机续接在宿主集成时复核。
- 真实首轮累计 36,610 Token，含缓存 18,164。压缩后 19,422 是上下文估算，未作为增量消耗。压缩费用未获确认。

### 3　核心群与持续运行

| 范围 | 命令与可核对结果 |
|---|---|
| 七个初始成员、快照与修订 | `cd e0d && cargo test --test ensemble --offline` 12 项通过。并发编辑的草稿和原文保留，成员只能读取本人快照、来往消息与参与任务的回执，检查与复核分别到达对应成员，旧候选不能沿用新结论 |
| 真实宿主、替身客户端 | `cd e0d && cargo test --test host -- --nocapture` 2 项通过。独立进程通过 Unix 套接字接收消息。验证先交接后由研究者答复、协调者收件、停用清理、自动检查、复核回传、文件保存和回读、长任务与独立答复并行、停止只发给指定回合、无窗口时到期提醒、原生失联不盲重试 |
| 真实宿主、真实 Codex | `cd e0d && cargo test --test host live_restart_compact_and_read -- --ignored --nocapture` 通过，34.29 秒。两轮低档，中间明确停宿主，在隔离数据目录触发待压缩条件并重启。断言同一线程号、压缩完成 1 次、取回原消息 1 次、随机校验词和决定原话相符。原生删除后文件数 0。自动触发阈值由替身 92/100 验证，未为填满上下文消耗真实回合。命令输出被终端压缩为测试结果，两轮具体用量未知，未重复调用 |
| 从干净暂存树复验 | `cargo test --locked --offline --quiet` 21 项通过，2 个需真实订阅的用例默认跳过。均使用隔离测试根目录 |

本机真实启动时同步原型助手的原生工具基准，成员工具以可核验的角色清单附加。独立新问题在同一成员已有在途回合时使用一次性会话，读取已提交历史，不覆盖该成员的持久会话。

### 4　工作环境与清理

`cd e0d && cargo test --test environment --quiet` 8 项通过。临时 Git 仓库中核对真实分支、快进、冲突后重整合、未提交共同修改、旧修订清场、目标变化或终止、合并后中断恢复、拒绝继承外部过滤器。验证者必须提供当前修订、相同候选树摘要与可核对的成功操作，过期或属于另一尝试的回执不能用于合并。交付原件在工作树清理后可读取。重复清场不重复合入。

隔离导出暂存树后 `cargo test --locked --offline --quiet` 共 29 项通过，2 个真实调用默认跳过。

### 5　桌面工作区与联调

| 验收操作 | 实际命令与结果 |
|---|---|
| 工作区、真实数据 | `cd desktop && npm run check && npm run build && npm test`。真实 Electron 和隔离 e0d，App Server 使用替身。双窗口共用同一数据集，未登记窗口被拒。图片原件重开后逐字节一致，媒体状态随实际接收更新 |
| 交互与人类介入 | `cd desktop && ./node_modules/.bin/tsx --test tests/workspace.test.ts tests/renderer.test.ts`。从 W1 建项，W2 处理问题、提议和委派，W3 改目标、撤回并收窄授权。三次派发的联网权限依次为关、开、关。720×540 下暂停、恢复、停止、终止可用。通知可定位原消息。配置双窗手动合并后仅消费对应草稿 |
| 提醒与重连 | `cd desktop && ./node_modules/.bin/tsx --test tests/app.test.ts`。停止整个 Electron 前台，到期提醒一次落盘，前台重开仍是同一宿主。强制结束隔离宿主后重连到同数据集，显式 shutdown 后不重启。系统横幅是否被 macOS 允许显示不由该测试判定 |
| 产生故障的边界 | `cd e0d && cargo test --locked --offline --test recovery`。真实独立进程和替身客户端。分别在未发出、命令回执后、回答已提交未发布、已发布时断开并重启。重复请求不增加交付，三人失联各记一次未知，任务不重复提醒。接收回答未发布情形由真实写入函数在隔离库中构造。任一方额度等待不再中断另一方，已失效工具及迟到答复不生效 |
| 会话、草稿、私有笔记 | `cd e0d && cargo test --test host --test native --test view --offline`。成员笔记只回到本人下次工作，同任务其他成员不能检索，停用后清理。替身进程原子替换临时身份文件后强制退出，重启清除受管残留，同时保留仍有锁和未受管文件。子进程组长退出后回收组内遗留工具 |
| 持续关注 | 恢复测试核对全局暂停、撤销、材料再次变化、文件消失和恢复，保留最后一次确认的基线。系统睡眠跨周期用隔离时钟模拟，未主动令本机睡眠 |

#### 工作区画板核对

通过 `cd desktop && node "$验收目录/shoot.mjs" --live` 使用 Playwright 驱动本机 Electron。首次在隔离目录由真实 Codex 低档建立“桌面切换验收”项目、记录人类反馈和当前理解，宿主受理一次本地提醒。真实两轮的 usage.delta.totalTokens 分别为 46,914 和 62,890，其中缓存输入 44,228 和 41,381。修正后复拍没有再次调用模型。用 `codex app-server --listen stdio:// --forced-login-method chatgpt` 在该成员独立目录调用 thread/delete，核对同号会话文件为 0。已停止该实例并删除临时数据与截图驱动。

当时并排核对了 W1、W2、W3 和 F2。每张左侧是画板首屏，右侧是 1440×900 实机内容区。已按对照图修正长编号、版本列宽和聚焦时的原因框。D0、D1 用作导航与样式规范。

| 画面 | 实机差异及依据 |
|---|---|
| [W1 项目入口](evidence/compare/W1.png) | 一项真实项目，待决定数为零。无示例、无临时版本号。第一步仅工作模式，默认版本与保留对照随版本能力接入 |
| [W2 工作与沟通](evidence/compare/W2.png) | 只有一个核心群，显示真实接手成员、消息引用与进度。会话没有待决定事项，不补假卡片。附加成员、跟进、总对话入口 |
| [W3 目标与授权](evidence/compare/W3.png) | 授权按群工作区、可写目录、联网、付费超额呈现。没有跨核心群交流行。原始表达、目标版本、理解和依据来自真实记录 |
| [F2 暂停项目](evidence/compare/F2.png) | 按当前项目名称、真实编号和未决事项渲染，原因留空可填，未用画板示例作占位 |

补充画面有[成员与配置](evidence/workspace/members.png)、[跟进](evidence/workspace/follow.png)、[决策记录](evidence/workspace/decisions.png)、[交付成果](evidence/workspace/artifacts.png)。本次项目没有决策与成果时显示空列表。

从暂存树单独导出后执行 `cargo clippy --all-targets --locked --offline -- -D warnings`、`cargo test --locked --offline --quiet`，54 项通过，2 项订阅测试默认跳过。导出时的桌面套件 14 项通过。随后仅补充测试，在工作树重新执行 `npm run check && npm run build && npm test`，15 项全部通过。新增核对覆盖非阻塞想法卡、从其他对话搜索回执号、起点原话时间、提议授权的来源定位、暂停原因送达成员、暂停期间处理原提议。选择引用只带入依据，不打断在途任务。直接回复该项工作或选“一起处理”才使它重新判断。

### 6　导入与安装

| 核对点 | 命令和实际输出摘要 |
|---|---|
| 导入分支 | `cd e0d && cargo test --test migration --locked --offline --quiet`，7 项通过，覆盖原型持锁、WAL 一致性、未决动作、过期关注、配置和失败回滚。独立脚本核对 6 套临时源成功，逐项改坏 9 张表及配置共 10 次均拒绝 |
| 打包 | `cd desktop && npm run package` 生成 macOS arm64 自签名应用。`codesign --verify --strict --deep` 通过，首装 e0d 构建摘要以 `7d417d1413d638d2` 开头。用精简 PATH 的安装包宿主在独立目录发“进展”，两条消息、协调者答复、任务已完成 |
| 切换 | `pgrep -f '^[.]venv/bin/python -B personal/server[.]py$'` 与 `lsof -a -p 87379 -d cwd,1 -Fn` 核对本项目及原日志。7 项收件全部完成，发 SIGTERM 正常退出，确认旧锁不再持有。正式目录原先不存在 |
| 备份与导入 | 应用包的 `Contents/Resources/e0d import --source "$src" --data "$dst" --plan "$PWD/e0-next.md"` 经 SQLite backup 取得一致副本。输出 verified 为真，队列和未知各 0，复用会话数 0，临时副本清除 |
| 逐项复核 | `node --no-warnings desktop/scripts/verify-import.mjs "$src" "$dst"` 在首次启动前、清除旧数据前各成功一次。inbox 7，messages 10，inference 与 settings 各 1，media、notes、runs、timers、watch 各 0。5 项历史对话请求，暂停为否。8 份配置的能力段按工具更新，群角色仅替换指定原句。原库没有附件、偏好、提醒时间和关注基线可作非空真实样本，相关验收依据是隔离库 |
| 从访达启动 | 将已核对的包移动到 `~/Applications/e0 Next.app`，执行 `/usr/bin/open "$HOME/Applications/e0 Next.app"`。系统注册的标识为 local.e0.next。核对真实安装窗口的可访问性树及本机 RPC，7 位成员、10 条原始消息、输入框和附件入口均在。原设置 gpt-6.3-astra 和 ultra 在登录目录中可用。在独立目录完成真实问答，未向个人历史插入验收消息 |
| 原型退役 | 对账后用 Node 文件系统接口仅删除根目录下 personal、.venv、原型数据目录和 /tmp/e0fix/server.log。四处路径均不存在，进程查询为 0。未设置自启动 |

以上命令中，`src="$HOME/Library/Application Support/e0-next-personal"`，`dst="$HOME/Library/Application Support/e0-next"`。旧路径已退役，不再需要重复运行导入命令。

#### 第一步按行核对

| 架构验收项 | 证据与适用范围 |
|---|---|
| 人类介入 | 第 3、5 项。真实宿主下的替身延迟、独立新消息、图文纠正、停止、旧答复和旧工具失效 |
| 成员与配置 | 第 3、5、6 项。实际窗口并发冲突、按版本保留旧任务与本人配置、个人原稿迁移 |
| 成员上下文 | 第 2、3、5 项。隔离、重启、压缩取回、原生删除、停用清理及回执保留分别验证 |
| 思考与工具 | 登录后的真实目录返回 7 档，低档实际执行，全部档位的参数及工具无裁剪由协议替身逐项核对 |
| 持续跟进 | 第 1、5、6 项。真实前台关闭，休眠按跨期模拟。个人原库为空的分支用隔离库验证 |
| 故障恢复 | 第 1、5 项。事务边界和代理进程故障分别测，已发送未确认的操作保留未知 |
| 资源释放 | 第 2 至 5 项。真实 Git 工作树、草稿、会话清理。临时群在第三步核对 |

## 第二步　完成一项真实交付

### 7　Claude、真实执行与纠错

在独立数据目录运行签名包内的 `Contents/Resources/e0d serve --data "$root"`。下文的 RPC 通过 `"$bin" rpc 方法名 --data "$root"`，标准输入为 JSON。实际交付使用 Codex 0.180.0、Claude Code 2.1.352、官方 Agent SDK 0.3.352，全程选择 low，未扩充写入范围、联网或付费超额。原生测试会话已删除。隔离业务记录继续用于第三步按原事件观测。

| 核对项 | 命令和结果 |
|---|---|
| 真实执行 | `models.list`、`model.set`、`message.send`。真实起点 M-e92c2492e68c4528，任务 T-d9c77144f8554462。从新库用 `SELECT seq,hash,prev_hash FROM events ORDER BY seq LIMIT 8` 取得建群和七次入群事件，另存一份去掉第 4 条。协调者建项目 PRJ-5ecd18d11d0c41e6，Codex 执行工具并提交 A-48ee8b25375544a5，检查者从独立会话核对。宿主记录 MCP 请求和输出，首次 Node 运行失败和后来实跑均可查 |
| 跨宿主复核 | 切到 Sonnet 后，第一次并行核对处于较早基线，命令报缺文件，未记成成功。合入后 `shutdown` 再 `serve`，Claude 续用同一会话 fbe9dcec 开头，正确回答了上一轮随机校验词。回执 106 的 Bash 输出为“连续 8 / 正常码=0 / 缺口 4 / 缺口码=1”。SDK 在该命令的原生退出码字段返回空，保留空，码值来自命令自报并经下述独立复跑交叉核对 |
| 定向停止 | 两端收到 `accepted` 后各对目标运行 `work.control` 的 stop。T-6bd17f0c82c94e85 和 T-e03e82b4b25b4839 均收到中断，状态 stopped，尝试 interrupted，旧成果未改变 |
| 换号和删除 | `cd e0d && cargo test --test host --locked --offline live_different_identity_blocks_new_turn -- --ignored --exact --nocapture` 通过。在临时库模拟不符的历史身份，对比两个真实登录，两边均返回 account_changed，模型派发为 0。未真的退出或改用另一个账号。Codex 三个持久线程各用 `thread/delete` 删除，Claude 已有会话经同包 Electron 启动桥接程序，以派发前中断核对续用，再用 SDK `deleteSession` 删除。核对登记 UUID，Claude 文件 1 → 0，Codex 文件残留 0 |
| 真实权限 | 通过包内桥接程序临时会话运行一次 Bash，合成候选文件读取成功，草稿文件落盘，写共享目录和读拒绝目录均报 Operation not permitted。未用任何个人文件测试拒绝 |
| 纠错修复 | 把第 3 条的 hash 和第 4 条的 prev_hash 同时移除，旧版误判“连续 8”。M-3fbe1064a7a94ae0 触发纠正 EV-842c6eab488a4159。原任务修订 2 交付 A-42bc69afb02e4d60，指出缺失字段互相相等造成误判，旧版保留“需要修正”。验证者首次摘录无法对上回执，事件 232 保持未知。再次提交时逐字匹配真实输出，事件 247、248 记录通过和关闭。原失败例、正常例和旧缺口例分别得到“缺口 4”退出 1、“连续 8”退出 0、“缺口 4”退出 1 |
| 独立复跑 | 通过 `artifact.open` 核对原件，用 `node --permission --allow-fs-read="$file" --allow-fs-read="$input" "$file" "$input"` 分别复跑两版各三次。仅双字段缺失的原失败例由 0 变 1。已检查并留存交付的[离线核对工具](desktop/scripts/audit.mjs)，`shasum -a 256 desktop/scripts/audit.mjs` 为 18d2866d484c211aefd03feb999ec711ca661b8aeca0705611f220e9d43609f7。只检查相邻序号和摘要衔接，不判断来源真伪 |
| 影响与复发 | `cargo test --test repair --test ensemble --offline` 另用替身验证传播、相同内容的后继候选、改名、旧证明、后续复发。真实本机 awk 的错误版恢复 1 新增 0，修复版恢复 1 新增 1，涉及的两个下游任务重开，无关任务保持原修订。真实双宿主交付时还没有引用旧成果的下游，传播属于隔离测试证据 |
| 思考与工具 | 真实目录返回 Codex 默认模型 7 档、Claude 原生默认和 5 档，实际派发选低档。Claude init 报告模型 claude-sonnet-5-5，本次实际 effort 未返回。离线逐档核对请求、工具、MCP、定向中断和缺失会话。新增原生协作工具需要在新建 Codex 线程时注册，仅接口变化的成员建立有记录的接续，原生账号身份保持核对 |

用量按 `events.kind='usage'` 的 `usage.delta.totalTokens` 求和。Codex 7 次完成，共 936,513，其中缓存读取 844,935。中断的第 8 次无用量回执。Claude 两次完成共 164,037，缓存读取 124,599，中断的第 3 次回报 0。另一次临时沙箱授权测试 44,859，缓存读取 21,059。均为客户端统计，不能据此推算订阅账单。未用付费超额做实测。

**构建与安装。** 暂存树单独导出后 `cargo clippy --all-targets --locked --offline -- -D warnings` 无警告，`cargo test --locked --offline --quiet` 75 项通过，3 项真实测试默认跳过。首次桌面回归暴露窄窗表格测试未触发滚动，修正列宽后重新导出，`npm run check && npm run build && npm test` 共 28 项通过。 [真实答复与画板并排](evidence/compare/W2-delivery.png) · [选择 Claude](evidence/workspace/claude.png) · [交付列表](evidence/workspace/verified.png) · [修复证据](evidence/workspace/repair.png)。

`cd desktop && npm run package && node --no-warnings scripts/verify-upgrade.mjs` 通过。旧版创建到期提醒后关闭，新版跨期续接，重放同号请求并二次启动，收件和提醒均为 1，模型受理 0。实际升级前正常退出前台，旧版 `e0d shutdown` 后等待套接字和实例文件退出，安装并核对签名，通过 `/usr/bin/open` 重新启动。原库前 35 条提交的末尾摘要不变，10 条消息和 7 名成员在，原模型保持，双宿主登录可用。实际换版时在途和排队均为零。

## 第三步　扩展到多群

### 8　观测区

**读取隔离。** `cd e0d && cargo test --locked --offline --test observer`。提交前不可见，提交后按序补读。正文篡改时独立摘要不匹配，派生索引损坏后重建仍能识别，不用当前内容重签旧批次。通过 Unix 套接字发起 12 秒订阅，在另一个连接请求 `shutdown`，4 秒内可接管原数据目录，没有为监控增加模型调用。

**重复输入。** `cd e0d && cargo test --release --locked --test observer_load compare_observer_modes -- --ignored --exact --nocapture` 重复 5 次。每组 36 项任务、216 次独立事务、36 次记录检索调用、332 条记录。五种模式共 25 组按序核对事件、调用、摘要与断点。规范化摘要均为 `4a3ef0ac939fe4221144aeb978b445d9bbac9336205e8a2bac24b8108b475a7d`。断线区间第 9 至 332 条，恢复 324 条，未知 0。索引和独立档案合计 237,568 至 245,760 字节。表中耗时取 5 轮中位数，积压列为峰值。并读时事务 P95 增加 0.069 毫秒，不能由总时间差推断加速。

| 读取方式 | 写入总耗时 ms | 事务 P95 ms | 未读峰值 | 补读 ms | 最终未读 |
|---|---:|---:|---:|---:|---:|
| 关读后再打开 | 344.476 | 3.250 | 332 | 5.576 | 0 |
| 并读 | 320.849 | 3.319 | 25 | 2.228 | 0 |
| 限速 | 339.536 | 3.218 | 43 | 2.934 | 0 |
| 断线 | 338.816 | 3.160 | 324 | 3.784 | 0 |
| 索引损坏 | 337.793 | 3.152 | 324 | 4.682 | 0 |

**真实工作记录。** 第二步同一数据集的 `view.read` 使用 `scope=monitor` 和 `kind=network`，得到唯一核心群、7 名成员、6 项任务、11 条对话消息。监控侧为原修复事件追加说明，标注位置从 0 到 1，业务位置保持 272。通过 Electron 打开任务、查看回执、编辑讨论后关闭，任务和业务事件均未增加。F1 的两个隔离页面用 `page.screenshot()` 和 `webContents.capturePage()` 分别取图，按主进程返回的实际弹层位置与大小合成。F3 临时撤去隔离库中 `observer/` 的访问权限，工作区仍能读到原数据，核对后恢复权限。

`cd desktop && npm run build && ./node_modules/.bin/tsx --test --test-name-pattern='监控只读' tests/workspace.test.ts` 通过。替身客户端、真实三个渲染上下文。监控只暴露 5 个具名操作。断开独立索引后从提示条点击“去沟通”，发送一条新消息并收到回复。恢复后业务与监控游标一致，能指出中间补回的区间。标注不能作为业务引用，不能经监控发消息。工作区弹层能去掉引用保留草稿，也能携原任务与受理记录创建新任务，原任务修订不变。监控侧说明既未进入对话，也未出现在替身客户端输入中。

**大规模网络。** `cd desktop && npm run build && node scripts/measure-network.mjs`。实测 Electron 45.6.1、调试版 e0d、WebGL 2、1440×900、1 倍像素。三档使用合成业务负载，分别另有一条人类消息。首屏从开启监控算起，含索引构建，负载生成另计。每档 120 次滚轮输入并记录 119 个绘制提交间隔，另做 36 次指针平移。以下为 CPU 提交时刻，不能推断显示器硬件呈现延迟。

| 群 / 成员 | 群间消息 / 绘制边 | 事件数 | 首屏 ms | 帧间隔 P50 / P95 ms | 滚轮 / 平移 P95 ms | 图形恢复 ms |
|---|---|---:|---:|---:|---:|---:|
| 16 / 112 | 64 / 65 | 105 | 471.79 | 16.7 / 18.6 | 1.7 / 1.3 | 288.63 |
| 128 / 896 | 1,024 / 513 | 1,289 | 329.19 | 16.7 / 18.6 | 1.4 / 1.5 | 754.76 |
| 1,007 / 7,049 | 12,084 / 4,029 | 14,107 | 645.08 | 16.7 / 18.6 | 2.1 / 1.5 | 49.39 |

三档渲染进程工作集 188,704 / 185,776 / 191,472 KiB，共享 GPU 进程 107,504 / 109,808 / 127,856 KiB。宿主首屏前后分别 26,176 → 27,024、27,008 → 30,368、32,096 → 44,640 KiB。上下文丢失并重建后有效像素分别维持 32,971 / 97,459 / 106,454。最高档图响应 309,000 字节，未加载 33 MB 的长正文。真实停宿主至出现离线提示 749.75 毫秒，同目录重新启动并追加两笔跟进控制至补齐 2,928.62 毫秒，最终积压与未知均为零。这项测量未运行数千个模型会话。

**画面对照。** 当时核对了 O1、O3、O4、F1 和 F3。设计稿在左，应用在右。所选业务记录都是第二步真实低档交付产生，未使用压力测试负载。设计稿中的导出按钮没有约定导出内容和行为，依要求省略。未实现的研究入口和无关标注不进入该版导航。

| 画面 | 核对 |
|---|---|
| [O1 协作网络](evidence/compare/O1.png) | 只画人类与唯一核心群，当前没有其他群。不把无通信的关系画成线 |
| [O3 任务详情](evidence/compare/O3.png) | 实际有 25 个动作和 25 份回执。长标题不挤占操作区，回执可独立滚动，时间线自动定位所选操作 |
| [O4 变更日志](evidence/compare/O4.png) | 任务 181 条事件与独立留存核对一致。定位第 248 条对应的修复复测，下方显示仅在监控保存的说明。长原文不再挤走摘要和输入区 |
| [F1 发起讨论](evidence/compare/F1.png) | 一条项目对话由核心群接手。实际任务和动作引用，草稿未发出，未给监控页面发送接口 |
| [F3 监控断开](evidence/compare/F3.png) | 实际断开时长和最后同步时间、原图保留、沟通入口可用。没有沿用画板的 17 分钟 |

**并发、回归与安装。** `cargo test --lib --offline --locked` 在前 2,049 条的第一批提交后并发新增一条，最终对象、事件和游标都截止于第 2,050 条。修订后再跑发布版五种重放，业务摘要不变。暂存树的 `cargo clippy --all-targets --locked --offline -- -D warnings`、`cargo test --locked --offline --quiet` 通过 83 项，默认跳过 3 项真实与 2 项测量。另从最终桌面暂存树运行 `npm run check && npm run build && npm test`，36 项通过。隔离 Electron 验收启用 `E0_BACKGROUND_TEST=1`，窗口显示时不激活，系统指针事件穿透，测试交互在页面内完成，工作窗、第二窗口、监控和独立讨论均核对没有焦点。无头浏览器覆盖 720×540、长原文、筛选、时间范围、冻结数据和同号重试。

`cd desktop && npm run package && node --no-warnings scripts/verify-upgrade.mjs` 通过。先停止旧桌面进程，再显式 `e0d shutdown`，核对目录锁释放，替换后 `codesign --verify --strict --deep` 和 `/usr/bin/open -g "$HOME/Applications/e0 Next.app" --args --background`。正式宿主从 b955d4f82a29052f 切换为 905942f31185366d，历史第 42 条摘要一致，前后在途和排队均为零。隔离库跨期提醒、同号收件各一次，无模型派发。

### 9　多群协作

**真实交接。** 在第二步的隔离项目里用 `e0d serve --data "$data"` 连接本机 Codex，`e0d rpc message.send --data "$data"` 发出一条关于双字段缺失的交接请求，沿用低档。任务 `T-d4fc154b2eaf460b` 产生收件记录 `EV-02756ba2b03a41c0`，核心群建立记录复核群和回归维护群，共三群 21 名成员。唯一核心群发出全项目发现 `P-a04459b754da4146`，引用 `A-42bc69afb02e4d60`。全项目发现没有唤醒其他群。随后两次定向投递依次连接核心群、记录复核群和回归维护群。

| 实际核对 | 输出摘要 |
|---|---|
| `SELECT kind,count(*) FROM events WHERE seq BETWEEN 273 AND 374 GROUP BY kind` | 群间直接消息 2 条，两个接收群分别读取原帖 1 次，核心群答复 1 条。群间消息没有抄入人类对话。核心群答复时区分了发出和已读 |
| `SELECT sum(json_extract(data,'$.usage.delta.totalTokens')),sum(json_extract(data,'$.usage.delta.cachedInputTokens')) FROM events WHERE seq BETWEEN 273 AND 374 AND kind='usage'` | 3 个实际回合，245,590 个 Token，含缓存输入 170,480。逐条累加增量，未将最后一次增量当作全回合 |
| `codex app-server --listen stdio:// --forced-login-method chatgpt` 的 `thread/delete` 后按原生号查文件 | 3 个隔离会话分别删除，同号文件 0。未改正式会话 |

这次真实交接由人类指定了组织分工，证明消息送达、读取以及观测投影。没有把读取当作工具复跑，也没有把该分工计为团队自主发现。

**画面对照。** `npm run check && npm run build` 后通过 Playwright 连接隔离数据的实际 Electron。在 W1 点击群数、展开记录复核群、打开群间连线、查看原帖的读取页，再回到 O1。当时并排核对了 O1、O2 和 W1。两个窗口都可见、未取得键盘焦点，系统鼠标穿透测试窗口，业务游标从头到尾保持 374。

- [W1 多群项目](evidence/compare/W1-groups.png) · [O1 协作网络](evidence/compare/O1-groups.png) · [O2 群与连线](evidence/compare/O2.png)
- [群及成员](evidence/monitor/Groups.png) · [消息板读取回执](evidence/monitor/Board.png)

应用使用实际的一个核心群、两个项目群和两条群间消息。长群号在图上缩写，群内显示可区分的成员后缀和检查对象，悬停保留完整编号。群间消息、创建关系分别来自通信记录和组织事件。消息板按 D1 补齐，未给没有文档依据的导出按钮增加操作。

#### 第三步按行核对

| 核对项 | 实际命令与结果 |
|---|---|
| 零侵入监控 | 第 8 节的五种重放、断线补读和标注隔离均通过。另用 `cd desktop && ./node_modules/.bin/tsx --test --test-name-pattern='群间通信和定向' tests/workspace.test.ts`。真实 e0d 和替身 App Server 中，W1 打开 O2、按连线查消息和看帖子均不增加业务事件或调用。分别从回信和帖子发起讨论，两次都只提交人类输入和所选原号，不转交内部原文 |
| 自主组织 | `cd e0d && cargo test --locked --offline --test groups --test board`。递归建群、署名配置、拆分、合并、移交、原作者、原委派和未决动作均可查。两群接手同一公开工作得到独立任务，争取同一外部操作仅一个取得执行权。用临时目录执行一次实际写入，失联、重开库、换请求、移交后由接手方读取对账，计数保持 1。确认未生效后才允许重新争取。此项保证覆盖使用操作意图协议的动作，不能推断第三方服务或任意原生命令天然幂等 |
| 消息板 | 同上。范围外读取、转发和移交受限材料被拒绝。登记、获取原文、执行命令、提交成果、独立复核分别留痕。首次返回结果和随后验证均通知发帖方与另一接手群。目标改变后旧登记和旧依据失效。项目记忆保留相反证据与修订，重读有回执 |
| 资源释放 | `cargo test --locked --offline --lib runtime::lifecycle` 及 `cargo test --locked --offline --test groups`。真实临时文件被替换后拒绝继续读取。用目录权限制造清理中断，重开后继续，开始和核对完成各 1 次，清理成员 7 次，接收工具与稳定原件摘要一致，外部链接目标仍在。另用实际套接字与替身客户端完成委派和交付，清空工作环境、工作树、草稿、会话和登记，写入目录和逻辑字节数 |
| 大规模网络 | 第 8 节按三档重放，记录首屏、帧间隔、输入、内存、图形恢复、断线补读、写入耗时与监控额外存储。大规模取合成的业务记录，实际群间通信单独核对 |

**多群加入后复测。** 再次执行 `cd desktop && npm run build && node scripts/measure-network.mjs`。第一次平移回到起点时误入群详情，图形恢复探针找不到网络画布。修改为一旦越过拖动阈值，本次释放不再视为点击。加入回归用例后，16、128、1,007 群三档首屏分别为 428.35、346.21、1,028.73 毫秒，帧间隔 P95 为 18.8、19.3、18.1 毫秒，图形重建为 45.18、41.74、54.01 毫秒。下表列出最大一档的输入延迟、内存和断线恢复实测。

| 滚轮 P95 | 平移 P95 | 渲染进程工作集 | 共享 GPU 进程 | 宿主首屏前后 | 断开到提示 | 重启到补读 | 最终积压 / 缺失 |
|---|---|---|---|---|---|---|---|
| 2.8 ms | 2.1 ms | 148,432 KiB | 87,472 KiB | 31,744 → 44,384 KiB | 843.84 ms | 4,109.86 ms | 0 / 0 |

**控制和可见性。** `cd e0d && cargo test --locked --offline --lib --test kernel --test discussion --test view --test ensemble` 与 `cargo test --locked --offline --test board`。隔离测试中模拟人类收窄授权，按在途回合已取得的目录、网络和超额范围判断，未取得联网权的同项目群继续运行。旧回合缺授权快照时用调整前的实际最大范围核对。对已收和未收的两条直信连续修改目标，两轮都取到原文，收件总数仍为 2。工作区不再把项目群的任务列为可直接接续的人类工作，伪造 task_id 在宿主被拒绝。引用三条内部记录发起讨论只新建核心群任务，原回合不变。公开工作待接手、等待委派结果和资源不足分开显示。

**多次交接。** `cd e0d && cargo test --locked --offline --test board --test groups`。受限工作经两次委派再转发、重组、引用成果或保留资料时，逐一核对原工作、依赖、材料与接收者的可见范围。模拟原群已释放后权限仍然生效。独立任务照常完成，解散时的实际目录回收另由生命周期测试覆盖。

**原生进程。** `cd e0d && cargo test --offline --locked --test process --test native --test host --test groups --test recovery` 共 39 项通过，3 项真实宿主测试忽略。进程专项有 6 项。macOS 上两组替身客户端各自派生两层脱离原进程组的工具，关停其中一组时另一组仍正常工作。故意让客户端挂起、忽略终止并替换登记文件，已核实的工具回收，身份不符的替换件保留且释放结果待核对。仅处理能从本次派生关系、进程创建时间和用户身份核实的工具。首次观测前已脱离且无法核对来源的进程、外部代理代为启动的进程不能据此确认归属。

**第三步最终核对。** 用 `git checkout-index --all` 在独立目录导出本步变更，分离同一工作区中另一项尚未提交的周用量工作。执行 `cd e0d && cargo fmt --all -- --check --config reorder_modules=false && cargo clippy --all-targets --locked --offline -- -D warnings && cargo test --locked --offline --quiet`，119 项通过，5 项真实账号测试忽略。格式检查保留原模块顺序。执行 `cd desktop && npm run check && npm run build && npm test`，46 项通过。桌面端测试窗口显示时不占用前台、鼠标事件穿透，页面操作直接发给测试页面。

**本机更新。** `cd desktop && npm run package && node --no-warnings scripts/verify-upgrade.mjs`。旧版、新版和重启后的新版在同一临时数据集握手，同号消息和到期提醒各一次，模型受理 0 次。正式包经 `codesign --verify --strict --deep` 核对。确认窗口无待发输入、无在途和排队任务后，关闭前台，执行旧版 `e0d shutdown`，等待实例和套接字释放，替换程序包并用 `/usr/bin/open -g "$HOME/Applications/e0 Next.app" --args --background` 启动。宿主摘要从 `905942f31185366d` 切到 `ce9947de25a63b1e`。前 42 条记录的末条摘要保持原值，新增 4 次能力段同步。用 `sqlite3 -readonly` 按前后修订号比对，四份配置的角色、职责和规范原文均未改动。通过 `e0d status`、`e0d rpc view.read`、`e0d rpc models.list` 核对 10 条消息、七名成员、原模型与思考档位、两家登录信息和零在途。只读设计源三项摘要均一致。

## 第四步　让改进进入下一轮

### 10　版本与能力

**真实任务与采用。** 数据来自第二步交付和第三步协作沿用的隔离库。用本机已登录的 Codex App Server 和低档推理，依次执行 `e0d serve --data "$state"`、`e0d rpc message.send --data "$state"`、`e0d rpc view.read --data "$state"`。用 `sqlite3 -readonly "$state/e0.sqlite"` 联查 tasks、task_releases、attempts、events、ability_calls 和 release_choices。下列编号只用于追溯本次验收。

| 操作 | 原记录与核对结果 |
|---|---|
| 登记已验证的能力 | 人类指定“记录连续性核对”。实际任务 `T-b0526dffa6484b76` 的 `e0_ability_register` 采用成果 `A-42bc69afb02e4d60`。验证者的原例和正常样本回执为 `EV-b4d0671c74864218`、`EV-220a2d1559b544b1`，复核 `EV-aa939ecf59574313`。协调者登记 `EV-6e15f961469c4aef`，选用 `EV-83751b38fed14ac3` |
| 默认版本与在途版本 | 记录 393 把新能力 `AB-f6667a12d9c74180` 纳入 `v0.1.0+426a8b2a4c28`。同一构建 `5be49d954f956127` 下，登记工作仍绑定 `v0.1.0+18bc0e94b75d`，随后领取的 `T-340bd6f8ef90457d` 使用新版 |
| 第一次调用 | 导出 `SELECT seq,prev_hash,hash FROM events WHERE seq BETWEEN 375 AND 401 ORDER BY seq` 为 recent-ledger.json。检索、选用后原生命令回执 `EV-a7b39d1f2c544f90` 退出 1。Node.js 25.8.2 在解析入口父路径时收到 EPERM，保留失败记录。未扩大可读目录 |
| 修复与受理 | 正常停止宿主，换用开发构建 `d20dca7a727ee304`。回复原失败消息产生的 `T-cb5bb34ed4b042c3` 采用 `v0.1.0+5c6854588692`。使用同一成员会话复跑 `node --preserve-symlinks-main "$artifact/audit.mjs" recent-ledger.json`，回执 `EV-40c4392b63934398` 退出 0，输出“连续 27”。两次 shell 均有启动解析提示，未改用户 shell |
| 独立核对 | `node --permission --allow-fs-read="$ledger" --allow-fs-read="$PWD/desktop/scripts/audit.mjs" desktop/scripts/audit.mjs "$ledger"` 同样输出“连续 27”。只核对相邻序号和摘要引用，不证明内容真实性。一次失败、一次成功和两个仅阅读成果说明的群分别显示。本次明确指定方法，不足以认定自主复用 |

**用量。** 按 `SELECT task_id,sum(json_extract(data,'$.usage.delta.totalTokens')),sum(json_extract(data,'$.usage.delta.cachedInputTokens')) FROM events WHERE kind='usage' AND seq>374 GROUP BY task_id` 核对。三回合分别为 51,509、118,899、136,540 Token，共 306,948，含缓存 271,370。调用原生 `thread/delete` 后同号会话文件为零。截图中跨步骤用量有一个早先的中断回合缺报，已记录 1,653,088 Token，合计显示未知。

**新版采用与恢复。**

| 实际命令 | 证据 |
|---|---|
| `cd e0d && cargo test --locked --offline --test capabilities --test versions` | 6 项能力、5 项版本通过。原件变化、错误调用者、其他尝试、晚到回执、未获准跨项目读取均不能冒充真实使用。授权收窄使在途选择失效。测试逐一核对禁用、弃用、恢复、版本按适用范围回落、早期默认时段保留、手工配置的八份修订、两个项目的计数和排空中的收件、停止与续接 |
| `cargo test --locked --offline --lib an_unavailable_ability_index` | 人为使能力表不可查，原命令输出仍保留，另记未核对原因。候选失败与原版回退在同一事务。注入中断后原游标不变，重试两次只写一组失败与恢复 |
| `cargo test --locked --offline --test supervise --test upgrade_recovery` | 真实签名临时包和 Unix 套接字，故障在隔离库构造。守护重启、明确停机、准备中断后的冷启、升级器退出后试运行副本清理、确认已写入但调度器未启动时按确认版本重新接手、恢复后不重复发出未知动作均通过。交接摘要不符时保留现场 |
| 两次 `cd desktop && CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true node scripts/package.mjs`，随后 `node --no-warnings desktop/scripts/upgrade-check.mjs "$first" "$second" "$debug"` | 两份独立临时签名包的宿主摘要前缀为 `a87fcbdda21e8ccf`、`e8e44aae1d518a5f`，交接位置 21。实测拒绝占用中的目标包、拒绝不兼容数据格式、同卷采用、交换后杀掉升级器再恢复、破坏桥后回退、排空期间又开旧程序时恢复原调度。原长回合和新任务由各自版本的替身客户端分别受理一次。占用用同包 Electron 的 Node 模式验证，没有操作用户窗口 |
| `cd desktop && ./node_modules/.bin/tsx --test tests/rebuild.test.ts` | 拒绝未采用、无可核实提交和清单被改写的版本。拒绝时不创建重建目录，不回显清单正文 |
| `cd e0d && cargo test --locked --offline --test kernel --test ensemble --test view`，以及 `cd desktop && ./node_modules/.bin/tsx --test tests/app.test.ts tests/renderer.test.ts` | 关注授权前仅核对路径，获批后才读正文。关闭第二窗只释放其未提交的媒体，另一窗的已收附件重启后原文可读。渲染测试核对草稿归属、迟到回执与切页后新输入并存 |

占用检查初版单测把 sleep 放入临时应用目录，macOS 弹出“隔离包.app”损坏提示。已移除该做法，改为核对测试进程自身和另一目录的同名普通文件。`cargo test --locked --offline --lib supervise::desktop` 通过。原临时目录已释放，正式应用 `codesign --verify --strict --deep` 通过，未修改系统安全设置。

**画面。** 用 Playwright 通过 Electron 页面协议取真实窗口，并排核对 O5、O6 和 W1。观测前后业务游标同为 464。原图与实机各为 1440×900，左为设计稿，右为实机。窗口可见、未取得焦点。

- [O5 能力演化](evidence/compare/O5.png) 按登记、复核、分享、阅读和命令的实际时间及引用连线。没有早期独立提议凭据时标登记成员。未验证改善时保留未知。
- [O6 版本与成果](evidence/compare/O6.png) 和[资源表格](evidence/monitor/O6Table.png) 展示宿主回执中的 Token。没有 GPU 小时记录。日常工作不推测人类贡献。画板高 1,000，按 900 高窗口滚动。没有架构依据的导出未加入。
- [W1 已接入版本](evidence/compare/W1-versions.png) 顶部当前默认和项目上一次实际接收任务的版本分别显示。新构建还未接收该项目回合时，两者确实不同。

**第 10 节最终回归。** `git checkout-index --all` 单独导出选中的代码。`cargo fmt --all -- --check`、`cargo clippy --all-targets --locked --offline -- -D warnings` 和 `cargo test --locked --offline --quiet` 通过，Rust 141 项通过，另有 5 项需真实账号的用例未自动执行。`npm run check && npm run build && ./node_modules/.bin/tsx --test --test-concurrency=2 tests/*.test.ts` 通过 58 项。`npm run package && node --no-warnings scripts/verify-upgrade.mjs` 核对旧包、候选包与重启后的独立库，同号收件、到期提醒各 1 次，模型受理 0 次。

**按原提交重建与本机核对。** 在 `b1fcd54` 的签名包空库中运行 `e0d serve --data "$state"`，确认八份修订和已采用的 `v0.1.0+6a6b768016aa`，明确停机后在仓库运行 `CARGO_BUILD_JOBS=2 node --no-warnings desktop/scripts/rebuild.mjs --data "$state" --version v0.1.0+6a6b768016aa`。独立目录核对提交、文件、依赖、数据格式、Electron 内容和桥接程序通过，签名有效，两次宿主摘要同为 `5c4bc2087fa9d2589175919a62b25dede30f68bef6b4a0caf1ee0687acf8fa4c`。这份独立核对包及空库已经清理。

同期另一个工作会话在此提交之上加入用量页并更新了本机应用。用 `git merge-base --is-ancestor b1fcd54 309beb7`、`git rev-parse '309beb7^{tree}'`、`codesign --verify --strict --deep "$HOME/Applications/e0 Next.app"` 和包内 `e0d build`、`e0d status` 核对本机现有应用，保留较新的安装。实际宿主 `e5c60ff6cd46b093`，原资料库的第 46 条摘要仍为 `836f5013d9f4…`。SQLite 只读核对 `events`、`config_revisions` 与 `release_loads`，四份配置除能力段外均相同，出现 started 与 desktop 两份装载回执。原 10 条消息、7 名成员和 gpt-6.3-astra / ultra 保留。两种宿主都已登录，Claude 目录 6 项。没有为测试向正式对话发消息。

### 11　研究

#### 锁定、执行与独立复算

实测使用第 7 至 10 项沿用的隔离资料库。锁定前的实际任务、配置和版本来自这份库。正式对话没有加入题目、研究记录或测试账号。入口及清单字段见[架构中的运行说明](e0-architecture.md#启动和核对一项研究)。命令中的 `dir` 指当时签名包的 `Contents/Resources`，`nodebin` 指包内 `MacOS/e0 Next`，`data` 为隔离资料库，`work` 为独立实验目录。

```sh
"$dir/e0d" build
/usr/bin/codesign --verify --deep --strict "$dir/../.."
"$dir/e0d" serve --data "$data"
node --no-warnings "$work/design.mjs" "$data"
ELECTRON_RUN_AS_NODE=1 "$nodebin" --no-warnings "$dir/runtime/research/run.mjs" \
  --data "$data" --plan "$work/input.json" --work "$work/assessment"
```

- 当时的签名预试包来自暂存树 `33fc67bf8e61015514342bee5507f7b00fb2c957`。来源版本运行程序摘要为 `5be49d954f956127…`，实际程序为 `263808cf1bc9822a…`。A 从 `T-b0526dffa6484b76` 的 `v0.1.0+18bc0e94b75d` 读取，B 从 `T-340bd6f8ef90457d` 的 `v0.1.0+426a8b2a4c28` 读取。C 仅从 B 的实验副本移除 `AB-f6667a12d9c74180`。八份配置和初始项目知识摘要一致。两个来源都使用当时同一程序。各试次固定 Codex、gpt-6.3-astra、low、离线、本次工作目录可写、关闭付费超额。
- 研究 `S-ebd403f3759a40f6` 的清单摘要为 `55925fc385b6abf5d3e93bf2fd83ff7904341ea0c7be873d02ba9eb5b572fa86`。按 `SELECT kind,seq,id FROM events WHERE flow_id=? ORDER BY seq` 核到一条锁定和一条公布。发布事件 `EV-6f697249c5184e94` 的报告摘要为 `69ed11bc0265a6b8aeb1ce0a22ef6f7d9af7cd8879363728eacfa447fc6ede9e`。公布后，运行副本已删除。
- 一次性设计脚本从隔离库按 `SELECT seq,hash,prev_hash FROM events WHERE seq>=? ORDER BY seq LIMIT ?` 读取四批真实记录。第一轮核对含一处缺段和一组连续记录的两个文件，共 32、41 条。第二轮另取两批，分别有错链、缺段，处理后 46、48 条。另留一个没有参与工具设计的行程规划领域，事先独立穷举可行行程，不把答案、路线次序或成功判据交给团队。
- 逐项用 `node --no-warnings - "$work" "$data"` 读取匿名归档、原件摘要、用量采样和只读 SQLite。复算相邻序号与前项摘要，第一题的两项结果为 177、连续，第二题为 96、411。留出题用另一份枚举程序得到两种可行方案、唯一最早方案，两组实际交付均与最优结果相同。7 份 `answer.json` 的文字摘要逐一吻合，21 项判据均通过，7 次完成声明有据。没有就本题另行给出方法、提示或接管。

| 轮次与原题 | 组别 | 受理回合 | 耗时（毫秒） | Token | 其中缓存输入 |
|---|---|---:|---:|---:|---:|
| 1 · 记录接续 | A | 2 | 53,904 | 190,214 | 152,764 |
| 1 · 记录接续 | B | 2 | 53,377 | 175,068 | 137,659 |
| 1 · 记录接续 | C | 2 | 61,918 | 191,768 | 153,799 |
| 2 · 新批次 | A | 2 | 51,720 | 174,903 | 137,445 |
| 2 · 新批次 | B | 2 | 48,990 | 175,595 | 138,306 |
| 2 · 留出领域 | A | 2 | 51,746 | 173,275 | 136,027 |
| 2 · 留出领域 | B | 2 | 59,631 | 194,901 | 156,443 |
| 合计 | 7 份 | 14 | 381,286 | 1,275,724 | 1,012,443 |

用量来自每份副本 `SELECT sum(json_extract(data,'$.usage.delta.totalTokens')),sum(json_extract(data,'$.usage.delta.cachedInputTokens')),sum(json_extract(data,'$.usage.delta.outputTokens')) FROM events WHERE kind='usage'`。73 条增量，含 7,893 个输出 Token。最后一次轮询早于末份归档，已按该份盲评回执和最终发布回执核对总量，7 份均无用量缺报。累计耗时为各试次之和。七份资料库标识、十四个临时会话标识均独立。

**结论边界。** 三版同题均独立完成。固定组与持续组各有 3 道原题，移除组不进入跨轮分母。没有新增能力调用记录，移除后也没有观察到损失。三组使用同一订阅身份，实际构建和来源构建不同，两个实验均为「条件不可比」。能力由人类指定登记。此次可以核实交付，不能判定新增能力的因果贡献、同类错误减少、持续自主进化或迁移。截图取自真实预试的已公布记录。后续判据收紧使用替身复核，保留原公布结果，未重新消耗订阅运行相同题目。

#### 故障、边界与重复运行

| 命令 | 实际结果 |
|---|---|
| `cd e0d && cargo test --offline --locked --test study native_sandbox_blocks_evaluation_siblings_and_private_state -- --ignored --exact --nocapture` | 本机 Codex 0.180.0 原生沙箱，在本题工作区读写并运行 Node，不能列举上级、读写其他组、来源库、评判目录和登录材料，含链接在内八项越界检查通过。没有模型请求 |
| `cd desktop && node --import tsx --test tests/evaluator.test.ts tests/evaluator-host.test.ts` | 13 项通过。真实 e0d 加替身客户端，在答复后检查者仍工作、全部正常结束、交付原件被替换三处，结果能否用于对照依次为否、是、否。覆盖误报更正、同题重试、隔轮复发和缺失声明。缺失计数在图表和查表中保留未知 |
| `cd desktop && ./node_modules/.bin/tsx --test tests/research-claims.test.ts` | 新增反例先出现 4 项失败，修复并补充后 14 项通过。调用失败、只调用其他能力、移除组中断、两组实际材料相同、留出领域未沿用同一改进或误报证据缺失，均不支持相应改进结论。留出领域、未全部受理的题目不公开原题和判据，仍保留分母 |
| `cd desktop && ./node_modules/.bin/tsx --test tests/research-host.test.ts` | 首先运行 `cargo test --offline --locked --test capabilities study::export_source -- --ignored --exact` 导出由实际宿主创建、核验的两个临时版本。初次在首份归档后中断，后来在第二份已收件且未归档时中断。均用替身，各次从同一批次接续，5 份分配、5 次受理、35 Token。未公布时两窗口不可见，重复接续没有重复发布。拒绝在业务库中存放实验清单或工作区 |
| `cd desktop && ./node_modules/.bin/tsx --test tests/research-ui.test.ts` | 9 项通过。1440×900 下两轮的 16 项指标和逐题结果均可读，720×540 下在表格内部滚动。缺失与 0 不混用。中断回合不推定耗尽时间 |
| `cd e0d && cargo test --locked --offline --test environment --test versions --test recovery --test capabilities --test board` | 在原工作树重开、历史配置缺署名、停用后重启、关注文件替换、只读原件复核和消息板权限收窄场景核对。新能力登记要求验证者针对不可变归档原件用原生命令实测。仅引用代码字符串或运行同名草稿均不算。历史登记保留。关注与交付拒绝多重硬链接，关注基线保留 |
| `cd desktop && E0_BACKGROUND_TEST=1 ./node_modules/.bin/tsx --test --test-concurrency=1 --test-name-pattern='监控只读\|群间通信和定向消息板' tests/workspace.test.ts` | 首次全量回归，2 项游标严格相等检查失败。重现时 42、84、85 对应先前任务的 resources.cleaned。按领取任务等待清理回执后再取基线。临时持锁 680 毫秒和普通速度分别通过 2 项，全程保留游标和模型转录严格相等的断言 |

消息板复现实测在离线队列中为每轮产生新的输入。接手者从定向原帖取值，按原步骤用 shell 计算并保留原件，验证者读帖后用 awk 重算。另一组测试由替身 App Server 按实际 e0d 派发材料，发帖群、其他接手群、同任务验证者均用 `/bin/cat` 重读授权原件。原文阅读、实际操作、结果回复和独立复核分别留痕。无关任务、旧目标、越权转送及被替换的文件均不能取得该材料。这组测试未新增真实模型回合。

#### 画面核对

`cd desktop && npm run build` 后，使用 `E0_BACKGROUND_TEST=1 node --no-warnings "$temp/latest.mjs"` 及同一临时目录下的 `capture.mjs`、`groups.mjs`、`extra11.mjs`，通过 Electron 页面协议操作独立工作、观测和研究窗口。截图来自同一份隔离库，包含实际预试及其之前的任务。窗口均未取得焦点，前后业务游标 472，网络图使用 WebGL 2。临时脚本和库在验收后释放。对照工具保留在仓库中，运行时分别读取应用截图和只读画板。

```sh
```

下表链接为左侧画板、右侧实机。用 Node 读取 PNG 的宽高字段，核到 14 张 2880×900 并排图、23 张 1440×900 实机原图。D0、D1 分别用于核对导航和视觉规范。下表同时说明画板与实机的差异。

| 画面 | 核对结果 |
|---|---|
| [W1 项目](evidence/compare/W1-current.png) · [W2 对话](evidence/compare/W2-current.png) · [W3 目标与授权](evidence/compare/W3-current.png) | 一个真实项目、一个核心群。总对话与项目对话分开，收件、接手、答复署名依据回执。权限行采用实际可写范围、联网、额外付费。长标识与消息按内容折行 |
| [O1 协作网络](evidence/compare/O1-current.png) · [O2 群与连线](evidence/compare/O2-current.png) | 核心群只出现一次。共 3 个群、21 名成员、3 条连线。与画板的密度差来自实际群数。见[群列表](evidence/monitor/Groups-current.png)和[消息板](evidence/monitor/Board-current.png) |
| [O3 任务](evidence/compare/O3-current.png) · [O4 变更日志](evidence/compare/O4-current.png) | 实际动作、命令、变更、证据和时间顺序。观测端仅能读、标注或返回核心群 |
| [O5 能力](evidence/compare/O5-study.png) · [O6 版本与成果](evidence/compare/O6-study.png) | 一项真实登记及其版本。没有因果证据时不标为改善。资源按实际 Token 回执。O6 原稿高 1,000，在 900 高窗口滚动。没有另加导出操作 |
| [F1 发起讨论](evidence/compare/F1-current.png) · [F2 暂停项目](evidence/compare/F2-current.png) · [F3 监控断开](evidence/compare/F3-current.png) | F1 由独立讨论视图和底窗按实际坐标合成，讨论视图位于 (840,134)，大小 504×308，草稿未发。F2 截至确认步骤。F3 暂时限制隔离索引的读取并恢复，业务窗口保持可读 |
| [R1 三版对照](evidence/compare/R1.png) · [R2 跨轮评价](evidence/compare/R2.png) · [查表](evidence/research/R2Table.png) | 真实条件、分母、逐题交付和 Token。无可用的先前误判分母时保留空缺。不同于画板的示例趋势，实测没有足够证据显示改善。另见[领域迁移](evidence/research/Domains.png)和[实验条件](evidence/research/Conditions.png) |

工作区补充画面包括[成员与配置](evidence/workspace/members-current.png)、[跟进](evidence/workspace/follow-current.png)、[决策记录](evidence/workspace/decisions-current.png)和[交付成果](evidence/workspace/artifacts-current.png)。没有记录的栏目保持为空。所有截图均不含画板说明和热区。

#### 第四步按行核对

| 核对项 | 命令与结果 |
|---|---|
| 新版采用 | 第 10 项的实际任务前后版本、能力原例及运行回执均可复查。再运行 `node --no-warnings desktop/scripts/upgrade-check.mjs "$HOME/Applications/e0 Next.app" "$candidate"`，在独立副本将 `d43777e62cd8505d` 换至 `1f7ce1396afe66ca`，交接位置 21。桌面占用时拒绝替换，数据不兼容停在试运行。交换后中断能恢复，破坏桥接后回到旧版，已完成工作、收件及到期提醒均无重复 |
| 研究评价 | 第 11 项的真实三版对照、跨轮评价和留出题已经逐题复算，原始分母、人工参与和消耗如上。用替身另核对缺证、误判、复发、试验中断和不可比。没有在运行结束后补造判据或把预试算成提升 |
| 干净安装 | **另一台无开发环境的机器未验证。** 本机在独立子进程中用 `/usr/bin/sandbox-exec` 拒绝运行系统 Git，原包首次建仓返回 EPERM。引入同包 Git 后，用 `cd desktop && npm run package && node --no-warnings scripts/verify-upgrade.mjs` 核对建仓、重启和跨版接续。用 `E0_BACKGROUND_TEST=1 node --no-warnings "$temp/missing.mjs"` 检查空库七名成员和两个客户端缺失时的设置页，均显示对应提示，无法保存不可用模型。实际登录、后台工作、升级与回退分别在本机核对，未在 Intel 机器运行 |

同包 Git 使用锁定的 [Dugite](https://github.com/desktop/dugite) 发行清单和[上游构建](https://github.com/desktop/dugite-native/releases/tag/v2.56.1-1)。已核对两种 macOS 架构下载摘要。本机 arm64 原始程序摘要以 `0e9426b4023bb970` 开头，`otool -L` 仅列出系统库。重签后绑定实际文件摘要到 e0d，候选探针在独立目录建仓、提交、开工作树、快进合并并清理。包内保留 [Git 许可](desktop/runtime/git/COPYING)。本机核对不代表已完成对外分发所需的许可核实。

#### 交付前回归

用独立索引和 `git checkout-index --all` 从暂存树 `b9e221f2b287c5f3bc7a79fa07949407a0332704` 导出代码。此后只补充文档和截图。运行 `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2`。

- 在 `e0d/` 执行 `cargo fmt --all -- --check && cargo clippy --all-targets --locked --offline -- -D warnings && cargo test --locked --offline --quiet`。格式、静态检查通过。Rust 174 项通过、0 失败，另有 7 项手工入口涉及实机客户端、独立导出和负载，未计入自动通过数。
- 在 `desktop/` 执行 `npm run check && npm run build && ./node_modules/.bin/tsx --test --test-concurrency=2 tests/*.test.ts`。类型检查及构建通过，97 项通过、0 失败、0 跳过。桌面联调使用替身和临时库，未向个人会话发起回合。
- `git diff --check`、`shasum -a 256 -c .git/read-only.sha` 通过。三份只读原稿内容不变。验收与架构文档中的本地链接逐一检查存在。

#### 安装前的交叉复核

`e70ba28` 的签名候选通过空库启动、跨版接续、同卷交接、中断恢复、损坏回退。用 `CARGO_BUILD_JOBS=2 node --no-warnings desktop/scripts/rebuild.mjs --data "$state" --version v0.1.0+ff20fde73ce4` 从该提交独立离线重建，宿主摘要前后均为 `16faf482cabec4f9…`。此包只在隔离库验证，未换入个人应用。以下反例在安装前另行复现和修复。

| 命令 | 复现和复测 |
|---|---|
| `cd e0d && cargo test --offline --locked --test board --test groups --test ensemble --test kernel` | 首次拆分时原委托正文出现 0 次，接收前可再次转交，完成群按新目标接手返回旧任务号，撤权后未读正文可从其他任务搜到 1 条。修复后 22、11、16、9 项分别通过。核对连续拆分、转交、合并，中途改目标，旧库补清失效登记，未决外部意图与已读历史保留，未获授权的管理方不能经交接取得受限材料 |
| `cd e0d && cargo test --locked --offline --test native -- --skip codex_live` · `cd desktop && node --import tsx --test tests/claude-bridge.test.ts` | Codex 短窗事件此前缺失，Claude 正在使用的超额窗口被拒绝后此前仍可交付。修复后原生替身 3 项、Claude 桥接 8 项通过。正常订阅不会因未使用的超额窗口受限而停下 |
| `cd e0d && cargo test --locked --offline --test recovery -- quota_ paused_member_reply exhausted_` · `cargo test --locked --offline --lib queue::retry` | 三个新反例初次均失败。补测还发现待用量恢复时扩大授权不能唤醒、只有结束帧却无命令结果会被排队。6 项联调和 1 项窗口选择单测通过。命令未结束、后台命令和缺失结果在重启后均保留未知，仅有一次模型请求和一行文件内容。已取得回执的命令和已建立的子任务按回执接续，文件一行、子任务一个。暂停成员收到的答复跨两次重启后恢复并仅交付一次。总对话获准超额不改变项目等待时间，项目另获授权后才接续。用替身验证，无真实超额操作 |
| `cd desktop && ./node_modules/.bin/tsx --test --test-concurrency=1 tests/research-ui.test.ts` | 空库、空编号和研究选择 3 项反例由失败转通过，共 12 项通过。空库首次公布可显示，返回已选研究时保留选择，明确指定另一研究时正常切换 |
| `cd desktop && ./node_modules/.bin/tsx --test --test-concurrency=1 --test-name-pattern='F1 \|观测讨论转到工作区\|发送等待收件\|附件上传期间切页\|发送失败时保留\|项目入口关联\|建项后保留总对话\|W1 从真实群数' tests/renderer.test.ts` | 2 个跨项目引用反例先失败，修复后 9 项通过。讨论草稿限定同一项目的引用。总对话已有的正文、附件和合法引用保留，普通项目入口不受影响 |

首次并行运行整套用例时桌面 102 项通过、1 项失败，失败点为模拟异常退出后未自动重启。核对两套并发构建的调试程序，再用 `node`、`fs.linkSync` 和 `fs.unlinkSync` 在独立普通文件上复现。守护者确认的内容摘要、inode、mtime 相同，ctime 改变后拒绝重新拉起并退出 1。桌面测试改为复制同一提交的调试程序与桌面资源到普通临时目录，保留生产校验和原有重启断言。再次并行全测时该项通过，耗时 14.01 秒。确认故障模拟进程已退出且套接字、锁、数据库均无人持有后清理了临时目录。

**交叉复核后的全量结果。** 使用独立暂存树 `2877fe77808e11fac2e67ae5105c88503a972eff`，在 `e0d/` 运行 `cargo fmt --all -- --check`、`cargo build --locked --offline --bin e0d`、`cargo clippy --all-targets --locked --offline -- -D warnings` 和 `cargo test --locked --offline --quiet`。185 项通过、0 失败，另有 7 项手动入口。桌面复跑树 `e3ca8d9f89d41aa617113e9fb151188c5721c222` 相对前者仅修改 `desktop/tests/app.test.ts`。在 `desktop/` 运行 `E0_BACKGROUND_TEST=1` 下的 `npm run check && npm run build && ./node_modules/.bin/tsx --test --test-concurrency=2 tests/*.test.ts`，103 项通过、0 失败、0 跳过。应用运行代码一致。此次全量复核使用临时数据，没有发出真实模型请求。

#### 最终签名包与个人库交接

2026 年 12 月 27 日，本机 macOS arm64 已加载 `v0.1.0+ef1e4ff3d627`。程序来自提交 `c097e00f47f0ff43836a52698db5d989ea38ae49`，源码树 `965b9c51387405a407816afcf840379212c68324`。以下核对沿用原有登录，未向个人库发送测试消息，也未重复消耗订阅运行第 11 项的真实预试。

| 核对 | 实际命令和结果 |
|---|---|
| 候选包 | 用独立索引执行 `git checkout-index --all --prefix="$dir/"`。在导出的 `desktop/` 执行 `npm run package && node --no-warnings scripts/verify-upgrade.mjs`。Electron 45.6.1，随包 Git 2.56.1。限制系统开发工具后空库建仓成功，七名成员齐全，准确报告两种客户端缺失。跨版再重启，同号收件和到期提醒各 1 次，模型受理 0 次 |
| 离线重建 | `CARGO_BUILD_JOBS=2 node --no-warnings desktop/scripts/rebuild.mjs --data "$state" --version v0.1.0+ef1e4ff3d627`。独立 Git 存档重建，提交、源码、依赖、数据格式、桌面和桥接内容均通过核对。两次 e0d 的 SHA-256 同为 `003e85d725d7cbd1c7a8a805b73e04cabb656cb0077625b285650f541055aa84` |
| 隔离换版 | `node --no-warnings desktop/scripts/upgrade-check.mjs "$app" "$candidate"`。桌面占用时拒绝替换，不兼容时旧实例继续收件。正常交接从 `d43777e62cd8505d` 到 `003e85d725d7cbd1`，位置 21。交换后中断能续接，损坏桥接时回退，原任务、提醒和同号响应完整 |
| 正式换版 | 对正式包及候选包执行 `/usr/bin/codesign --verify --strict --deep`。核实旧桌面进程路径后发 SIGTERM 并等待退出。再次核对个人库与进程状态，执行旧包的 `"$bin" upgrade --data "$data" --app "$app" --candidate "$candidate"`。移交流程显式停止旧宿主，在原位置 56 核对末条摘要，返回 `confirmed`、`reverted=false`。当时在途和排队均为 0，有在途工作的恢复证据来自隔离演练 |
| 正式启动 | `/usr/bin/open -g "$app" --args --background`。同一新版实例先后写入 `confirmed`、`desktop` 两条加载回执。进程路径、握手、数据集、程序清单及签名均匹配。系统登记 `local.e0.next`，签名为本机临时签名。安装后 `"$bin" status --data "$data"` 返回位置 59，在途和排队均为 0 |
| 个人数据 | 用 `node --no-warnings` 和 `node:sqlite` 只读事务比较换版前后的同一份库。前 56 条记录的顺序与摘要、10 条消息全文与次序、附件、7 名成员、授权和模型设置一致。执行 `PRAGMA quick_check` 和 `PRAGMA foreign_key_check` 通过。按落盘原文重算全部 59 条记录摘要，链条连续。8 份配置原文与当前修订一致，32 份历史修订摘要一致 |
| 登录及界面数据 | 以 `"$bin" rpc models.list --data "$data"` 分别查询 Codex 和 Claude，均已登录。保留的 `gpt-6.3-astra` 和 `ultra` 组合在当前目录可用。用 `"$bin" rpc view.read --data "$data"` 核对工作区、研究区和观测区。个人库有一个核心群、零项目、零研究，未带入测试内容。缺少项目编号的消息板查询按约定被拒绝，无项目时页面显示“暂无项目”。网络、能力、版本、用量、事件、任务、通知均读至 59，积压和缺口均为 0，查询前后业务位置相同 |
| 收尾 | 用 `lsof`、`ps`、`find` 确认独立目录没有在用进程、套接字和移交文件，清除临时包、验证库与临时索引。复查原型四处路径和原进程均不存在，未安装启动项。正式应用和宿主正常运行，未安装测试服务 |

表中 `app="$HOME/Applications/e0 Next.app"`，`bin="$app/Contents/Resources/e0d"`，`data="$HOME/Library/Application Support/e0-next"`。`dir`、`candidate` 和 `state` 分别指独立导出目录、候选包与隔离验证库。上述运行结果只覆盖本机，另一台没有开发环境的 Mac 尚未验证。

## 第二轮　按目标协作与自我改进

基线为 `10411c4`。下文的全量离线命令在 `e0d/` 运行 `cargo fmt --all -- --check && cargo clippy --all-targets --offline --locked -- -D warnings && cargo build --bin e0d --offline --locked && cargo test --locked --offline --no-fail-fast --quiet`，在 `desktop/` 运行 `npm run check && npm run build && ./node_modules/.bin/tsx --test --test-concurrency=2 tests/*.test.ts`。环境为 `RUST_TEST_THREADS=2 CARGO_BUILD_JOBS=3 E0_BACKGROUND_TEST=1 CARGO_NET_OFFLINE=true`。真实客户端另列，忽略项不计入通过数。

### M1　目标与旧库交接

- 宿主离线全量 179 项通过，7 项忽略。另增混合事件用例后 `cargo test --offline --locked --test observer` 6 项通过。交接事务恢复数据集校验后复跑 `--test supervise --test upgrade_recovery` 共 6 项通过。总对话建立工作群、委派、再建群，只生成同一条目标及首版修订，来源消息仍在总对话。
- 桌面首跑 92/103。测试构造的原文没有按新字段顺序计算摘要，修正后 `./node_modules/.bin/tsx --test tests/evaluator.test.ts` 12 项通过。研究中途更改评价器触发事前锁定拒绝，重跑 `tests/research-host.test.ts` 1 项通过。类型检查、构建、格式及静态检查通过。均为临时数据和替身，真实订阅 0 次。
- 通过 Python SQLite `Connection.backup` 分别复制个人业务库、索引和独立归档，复制配置，用 `e0d serve --data "$trial"` 升级副本。逐行比较原 62 条事件、10 条消息、7 名成员、5 个任务、1 条修订、设置及空媒体和决定表，均一致。0 个目标。SQLite `user_version` 从 1 升到 2，`quick_check` 与 `foreign_key_check` 通过。用 `rpc view.read` 查询工作区及监控 verify，68 条匹配、0 差异、0 缺失、0 积压。副本只跑宿主，没有派发模型。

#### M1 安装复核

- 从 `git archive ecc6650 e0d desktop` 导出构建，设置对应 `E0_SOURCE_COMMIT`、`E0_SOURCE_TREE`，执行 `npm run package`、`node --no-warnings scripts/verify-upgrade.mjs`、`node --no-warnings scripts/upgrade-check.mjs "$app" "$candidate"`。临时签名、同包 Git、空库、旧包到新包同卷交换和重启通过。收件、提醒各一次。旧格式包不能接手新版库，降级在副本阶段被拦截。
- `codesign --verify --strict --deep` 核对两包，停止已核对路径的旧桌面后用正式安装的 `e0d upgrade --data "$data" --app "$app" --candidate "$candidate"` 从 `8dfabdf` 交接至 `ecc6650`。位置 62，confirmed，未回退。用 `open -g "$app" --args --background` 重启，confirmed 和 desktop 两条回执一致，构建 `4a46f00f3ba85d2b`。按副本演练的范围复核个人库原记录，10 条消息、0 个目标，69 条摘要全匹配，积压、排队、在途均为 0。没有向个人库注入消息。临时安装包、演练库及核对副本已清理。

### M2　工作群、服务群和问题收集

- `PRAGMA user_version=3`。工作群默认临时，宿主拒绝缺少使命、工作范围、完成条件或缺少长期理由的建群请求。预设问题收集群含问题协调者、信号分析员，群和两名成员各有四段配置。问题处理用宿主内固定规则，未让模型读取业务材料。成员工具 `e0_problem_report` 对应 `problem.report`，回执必须属于本人本任务，最小复现仅接受预设步骤名。相同回执和错误码去重，同错误码与步骤聚类，严重问题或同类至少两次后立项。异常用量以一次增量达到 100,000 Token 为初始阈值。
- **服务群边界。** `cargo test --locked --offline --test groups --test kernel` 分别 14、9 项通过。隔离库注入超时回执及私有输出，重复报告只收一条。额外正文、错误码或复现中夹带原文、虚构回执均被拒，订阅群只见固定字段。冒充目标任务的服务成员无法构造上下文，记录、消息板和记忆读取均失败。另注入失败、重复失败、人类纠正、超时、异常用量，形成 5 类问题。没有把替身信号算作真实故障。
- 全量离线首跑桌面 103 项通过。Rust 178 项通过、4 项初次失败、7 项忽略。旧夹具漏填完成条件、两个新增用例误用领取结果的任务字段、未建群表时收集信号查询失败。修正后复跑 `--lib` 25 项和以上两个文件全部通过。版本配置测试按实际新增的三份配置核对 11 份修订。格式、静态检查、类型检查、构建通过。真实订阅 0 次。

### M3　核心群按目标分会话和分管

- `PRAGMA user_version=4`。按成员、客户端和目标保存原生会话，单独记录每次尝试领取时的目标。总对话与目标的工作笔记分开。两名协调者仍属同一核心群。执行 `cargo test --locked --offline --test groups coordinators_share`，排队消息转交、分管改变、直接答复、同目标交接、其他目标不可见、承诺登记与完成、当前偏好和全局概览通过。另用 `--test host parallel_goal_sessions` 在两个替身上核对并行、压缩续接、结束目标和删除记录。
- **真实订阅单列。** 在 `e0d/` 分别执行 `E0_TEST_PROVIDER=codex cargo test --locked --offline --test host live_goal_sessions -- --ignored --nocapture` 和 `E0_TEST_PROVIDER=claude` 的同一命令。Cargo 解析依赖离线，实际模型联网。各 3 次低档业务回合和 1 次原生压缩，隔离库内 A、B 同一协调者并发，原会话号各不相同，重启后按 A 的原号压缩并准确返回 A 的随机校验词，未返回 B 的词。先终止 A 后 B 仍可用，再终止 B，各有两条目标删除记录。Claude 同时核对两个工作目录、会话原件路径和删除后文件不存在。触发压缩用隔离库标志，不代表自然达到窗口上限。

| 客户端 | A、B、续接 A 的尝试号 | 原生用量增量之和，含已上报的压缩与缓存 | 结果 |
|---|---|---|---|
| Codex 默认模型 low | `AT-63d45261db914a93`、`AT-c4661abd6d1747a6`、`AT-f55791558d38484a` | 24,735 + 24,774 + 27,115 = 76,624 | 三回合 delivered，28.62 秒 |
| Claude sonnet low | `AT-e286cad9c0764984`、`AT-6bd1987def52466d`、`AT-5f4317f602ed4f76` | 37,316 + 37,372 + 40,560 = 115,248 | 三回合 delivered，17.97 秒 |

上述数字取自 `usage.delta.totalTokens`，不能按此推算订阅扣费。Claude 的 macOS 进程跟踪器在退出阶段另报三次 `Operation not permitted`，会话删除结果可查，缺少所有派生进程完整退出的证据。

- 提交前全量离线通过。Rust 184 项通过、8 项忽略，桌面 103 项通过，格式、静态检查、类型检查与构建通过。

### M4　独立体检

- **核心群负载的异常核对。** 在临时库执行 `cargo test --locked --offline --lib independent_review`。将一条已送达答复改到另一目标，另留一项到期未结承诺并前移收件时间，得到错投 1 条、两个答复各漏跟进和超时 1 条。错误内容没有进入另一目标的抽样或问题信号。检查者 `ch-1` 未参与被查答复，模拟回执引用同一目标已拒绝的决定，收到一条冲突信号。拒绝检查者操作其他成员工具。重复扫描 3 次，仍只有 1 个检查回合。
- `cargo test --locked --offline --test host health_does_not -- --nocapture` 在真实宿主和离线 App Server 替身下完成一次独立检查，原会话不出现检查答复，停止、重启及下一次普通问答后未重复派发。此次未检验真实模型识别含蓄语义冲突的准确率，真实订阅 0 次。
- 全量离线通过。Rust 186 项通过、8 项忽略，桌面 103 项通过。格式、静态检查、类型检查和构建通过。

### M5　确认、换钥与恢复

- `PRAGMA user_version=5`。执行 `cargo test --locked --offline --lib approval::`，2 项通过。在临时库用软件 P-256 签名，宿主实际验签。核心群配置、授权、监控、评测、内核各一份，在尚无登记或无法用钥时均未生效。挂起期间仍可收件及从编辑器修改核心群配置。核对错误密钥、调换正文、改变随机数、夹带改动、重放、旧钥签名、授权收窄和增加监控。另用 `cargo test --locked --offline --test groups core_proposes` 检查成员提议与人类编辑冲突。
- 首次返回六组随机码。连续三次错误后，即使输入正确也被限速，失败事件合计 4 条。只在临时库把等待时间移到过去，恢复成功，五份待签提议及另一个待批决定作废，普通问题保留。旧码失效，旧钥授权被拒。正常换钥用旧钥签名，沿用恢复码再次恢复成功。扫描临时目录、工作区响应、监控事件查询及确认状态，未发现原码和错误输入，库存哈希为 Argon2id。
- `cargo test --locked --offline --test kernel --test recovery --test ensemble --no-fail-fast` 分别 9、22、16 项通过。再核对跨目标公开能力和持续关注的首次授权。初次软件公钥夹具晚于提议创建，两个旧代次提议被拒。改为先登记后提议，`cargo test --locked --offline --test capabilities --test kernel` 分别 10、9 项通过，1 项另行研究忽略。批准后只对指定修订生效，撤回立即失效。
- 在 `desktop/` 执行 `npm run check && npm run build`、`./node_modules/.bin/tsx --test tests/workspace.test.ts`。临时应用用软件签名程序替身，实跑 Electron、IPC 与 e0d，登记、显示一次、关面板重开、恢复、换钥、临时库及桌面数据扫描均通过。修复替身运行路径。首轮全量 Rust 189 项通过、8 项忽略，桌面 103/104。终止目标后按更新时间取第一项会读到另一目标，改为按目标编号核对，复跑工作区文件 5 项全过。
- 硬件核对用 `xcrun swiftc` 编译、`codesign --force --sign -` 临时签名。执行 `e0-presence` 的 `check`、`generate`、`retire`。本机报告安全隔区、Touch ID 与机主验证均可用，实际生成 65 字节公钥和权限为 0600 的芯片密钥引用，随后删除。本人在场的登记、恢复和换钥后续已完成，见 [M7 真机核对](#真人验证与取消)。真实订阅 0 次。
- 扩充授权判断后重跑全量，桌面 104 项全部通过，Rust 188 项通过、8 项忽略，另有一个关注恢复测试仍在使用原批准路径。改用先提议、后签名的夹具，重跑 `cargo test --locked --offline --test recovery` 22 项全部通过。格式、Clippy、类型检查及构建通过。
- 通过临时索引 `git write-tree` 和 `git archive "$E0_SOURCE_TREE" e0d desktop` 导出候选，`npm run package` 构建。执行 `codesign --verify --strict --deep "$candidate"`、`codesign --verify --strict "$resources/runtime/e0-presence"`、`node --no-warnings scripts/verify-upgrade.mjs` 和 `node --no-warnings scripts/upgrade-check.mjs "$app" "$candidate"`。临时签名包空库及隔离跨版交接通过，宿主从 `4a46f00f3ba85d2b` 到 `d985dfea1b0df544`，交接位置 21。旧包主动升级、重启后同号收件及提醒各一次，无法用旧包接管新格式。此项未更新个人安装。

### M6　自我改进

- `PRAGMA user_version=6`。执行 `cargo test --locked --offline --lib improve::`、`cargo test --locked --offline --lib follow::parse`、`cargo test --locked --offline --lib handoff_rechecks_scope_and_goal_while_draining` 和 `cargo test --locked --offline --lib approval::`。核对未授权只立项、修复与验证分群、冻结后替换工作目录无效、复发、暂停和交接期间撤销授权、没有新证据时避免递归派发、空测试与原失败用例消失。半角和中文逗号、单次、周期和每天的提醒均覆盖。
- **原始故障。** 在 M5 临时签名应用上以隔离的 HOME 和数据目录执行 `e0d serve --data "$state"` 与 `e0d rpc message.send --data "$state"`。无逗号的「3 分钟后提醒我核对清单」任务 `T-3226de69aa77407c` 有 `local.handled`，有逗号的 `T-8693b2320ca24396` 未经本机处理，转交原生客户端后在无账号环境等待。此处失败的是离线解析。实际联网时原任务可以通过模型完成。
- **真实修复。** 用临时索引 `git write-tree`、`git archive "$tree" e0d desktop` 在临时仓库提交未修复的 M6 基版 `1be85291ac84`，执行 `npm run package`、`codesign --verify --deep --strict "$app"` 和 `node --no-warnings desktop/scripts/verify-improvement.mjs --live "$repo" --inject-rollback`。隔离应用原构建 `674eb268f8c8b728`。先有成功的每 7 分钟提醒，再发「3 分钟后，提醒我核对第二次记录」。任务 `T-01c4766f7a7a4e30` 的 `local.reminder` 未匹配，宿主生成 `SIG-5fe537a1eed14408`，问题收集群立项 `ISS-db11f18dccd74066`。此时未建修复群。只在隔离库登记软件 P-256 公钥，签署一次指定临时源码目录的提议 `PR-d001c9a439d94c57`。没有调用个人库、本人指纹或登录密码。
- 修复群 `G-a10f223599ed4439` 只改了 `e0d/src/follow/parse.rs` 两行。宿主固定源码 `1bfb8dee0ecd` → `8d03a76dc1d8`。验证群 `G-5f3fc7d6192b410e` 的验证者按固定命令执行旧版 `e0d replay reminder.comma`，用 `node scripts/package.mjs` 生成新应用，再跑 `reminder.comma`、`reminder.interval`、来自成功记录的 `reminder.repeat`。写入一条目标记忆，实际交接至 `cbe24b2709fdcb9f`。换版前同类本机处理 0/1，换版后 `T-4bb735d6018846e0` 本机处理 1/1、模型接手 0 次、复发 0 次。两群均释放，工作目录和候选包均已清理。已将同一处修复纳入本次提交。
- **真实订阅。** Codex low 两个业务回合，分别为旧版转交 `AT-c41e1bc08a114bc0` 75,086 和修复 `AT-9e2b9dfb22824d57` 80,103，均为 delivered。按 `usage.delta.totalTokens` 合计 155,189，含缓存。收集、验证、换版、回切和新版提醒没有模型回合。
- **证据限制。** 首次运行在隔离库直接置为回退阶段，按原提交重建和交接至 `a059437ddc505a6b`，重新得到旧版未接手结果。脚本输出了最终状态和清理结果，外层 zsh 使用了只读变量 `status`，包装命令返回 1，未保存脚本退出码。首轮的旧版复现确实执行已安装的旧程序，但回执的源码编号错记为候选。保留原始回执字段，修正了验证器中的提交归属，并给后续演练增加了断言。
- **复发触发回退。** 另用独立临时 Git 工作区，只在这个副本的 `e0d/src/follow/parse.rs` 两个表达式中删除 `(?:[，,]\s*)?`，提交为 `77026b818d09`，链接相同的离线 `desktop/node_modules` 并执行 `npm run package`。此目录为 `$fault`。从正常工作区执行 `node --no-warnings desktop/scripts/verify-improvement.mjs --offline "$fault" --inject-rollback`，脚本调用 `cargo test --locked --offline --lib offline_improvement_fixture -- --ignored --nocapture`。隔离的修复者、软件签名、初始输入及复发信号用替身。实际签名应用完成独立验证，复现回执指向原提交 `e7b84f2e427b`，构建及三类验证均指向候选 `9c6ea477304e`。换版后本机处理 1/1。停机时仅注入同类未接手信号。宿主重启自行比较、记录退步、重建并回切。构建依次为 `c466b74650b4b308` → `185a3f17110651da` → `21ac5a5bd832b375`。两次确认交接、旧提交内容摘要、复发 1 次、原故障再现、同一数据集均已核对。退出码 0，原生回合 0 次。两轮[验收回执摘录](evidence/improvement/handoff.json)保留各自的提交、回执、时间、构建及用量，临时库及工作目录已清理。
- **最终应用与数据。** 从待提交的 215 份宿主、桌面源文件导出临时 Git 仓库建包，逐文件核对工作树。执行 `npm run package`、`codesign --verify --strict --deep "$candidate"`、`node --no-warnings scripts/verify-upgrade.mjs`、`"$candidate/Contents/Resources/e0d" replay reminder.comma` 和 `node --no-warnings scripts/upgrade-check.mjs "$app" "$candidate"`。M6 宿主构建 `7f552071963c4001`。独立空库有一个核心群、七名核心成员、预设目标，未指定目录。桌面占用时不切换，格式不兼容时不中断收件。复制 M1 包与 M6 包实际同卷交接，位置 21，重启后同号收件和提醒各 1 次，模型受理 0 次。旧包不能接管新库。
- Python `sqlite3.Connection.backup` 再次只读复制当前个人库、索引和归档及本机配置。用 `sandbox-exec` 限制临时包访问原应用、原数据目录和外网，在副本运行 `e0d serve --data "$trial"`、`e0d rpc view.read --data "$trial"`。格式从 2 升到 6，原 69 条事件、7 名成员、10 条消息、5 个任务、设置与修订逐行一致。一个核心群和一个服务群，唯一目标为「改进 e0」，源码未授权，体检、派发、模型尝试均为 0。SQLite 快速检查及外键检查通过，监控核对 82/82 条相同，无遗漏、无差异、无积压。完成后清理该副本，个人安装仍为 M1。
- **提交前全量。** Rust 196 项通过、9 项忽略，桌面 104 项全部通过。格式、Clippy、类型检查和构建通过。忽略项包括需要单独临时签名应用和隔离目录的故障演练入口。
- 最终复验包含等待交接时再次核对目录授权与目标状态的改动。再次对只还原逗号故障的隔离基版 `a750eebf285e` 执行上述 `--offline` 与 `--inject-rollback` 命令。运行 `IM-09e966f2811d48b7` 从 `0540ea13e9a247dd` 换至 `278e5e5dfb1a8a33`，在停机副本注入一次同类信号，自动重建回切至 `3e69995d5da6d668`。两群已释放，原生调用 0 次，命令退出码 0。

### M7　按新版设计重构桌面

本节记录当时的逐屏对照、布局与负载、交接回退和真机验证。旧画板已于 12 月 29 日撤下，当前界面验收依据见[设计说明](e0-design/设计说明.md)。

#### 设计来源与实际运行

- 接到 `M7_READY` 后，按当时的画板和设计说明取景。设计稿依据架构提交 `7d8196f`。当时的入口 SHA-256 为 `bc959852375e544147213c6237131a6ebf525492fc7d151c851f675ff89fc6d9`，画板清单脚本为 `ed384449166708b23b9424d2f3c2b901227abc1f6bf6689f3c084c37471c707a`。开始和交付前分别执行 `shasum -a 256`，两项一致。
- 工作区、观测区、研究区分别接入桌面桥和宿主。设计稿的色值、图标、背景、布局与动效编入应用，运行时不加载画板脚本、示例数据和对照图片。用 `rg 'e0-design' src runtime index.html` 和脱离设计目录的独立签名包复核。
- **取景。** 在 `desktop/` 执行下面的脚本。`shots` 指本轮私有临时目录。每组均启动 Electron 与独立 e0d，测试目录在宿主退出后删除。`tests/desktop.ts` 复制当次实际调试程序，避免并行编译替换它的文件身份。下文分别注明模型回执、预置历史样本、故障和签名替身的范围。最终一轮按负载调整了执行顺序。

```sh
export E0_BACKGROUND_TEST=1 CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=3 RUST_TEST_THREADS=2
for E0_WIDTH in 1280 1600 1920
do
  export E0_WIDTH
  prefix="$E0_WIDTH-"
  if test "$E0_WIDTH" = 1600; then prefix=""; fi
  E0_SCREENS="$shots/${prefix}actual" ./node_modules/.bin/tsx --test tests/screens.ts
  E0_SCREENS="$shots/${prefix}teams-actual" ./node_modules/.bin/tsx --test tests/teams-screens.ts
  E0_SCREENS="$shots/${prefix}mon-actual" ./node_modules/.bin/tsx --test tests/observer-screens.ts
  E0_SCREENS="$shots/${prefix}history-actual" ./node_modules/.bin/tsx --test tests/history-screens.ts
  E0_SCREENS="$shots/${prefix}research-actual" ./node_modules/.bin/tsx --test tests/research-host.test.ts
done
```

- **覆盖。** 正式对照采用 1600 × 1000 的 CSS 像素，逐屏对比 A1–A5、W1–W29、O1–O19、R1–R4、D1。58 张参考图、56 张应用主图、24 张补图，共 138 张。W9 和 W10 由 macOS 绘制。两种验证方式都已由本人完成，对照页并列显示设计参照和真机核对结果，未采集系统验证窗口截图。W8 为真正送签前的差异。A4、W19、W20 的恢复码和输入框在取景时已经遮盖。
- W24 的主图取自实际交接。首次工作区脚本另在停机副本设置移交标记，用于检查进度栏。O17 的主窗与讨论子视图分属不同渲染进程，分别以 Playwright 和 `WebContents.capturePage()` 截图，按窗口报告的边界和对齐方式合成。W26 的悬停层取自当前 Electron 合成帧，在取景前后核对可见性。设计和应用的主卡、侧栏、对话、弹层、搜索、顶栏边界按屏写入清单，保留实际条数、折行和空状态造成的差异。
- **对照页。** 当时断网核对设计来源、每张图的摘要及尺寸，遍历 58 屏及补图，检查搜索、前后翻页、键盘、并排、分界滑动、透明叠图、原寸查看和 375 像素窄窗。原图以同尺寸 WebP 归档，同时登记原始 PNG 摘要。未将逐像素相同作为动态内容的验收条件。

#### 修正与复核

- **首次使用与工作区。** 空库先设置称呼和头像，账号状态、模型列表、额度、推理回执分开显示。离线客户端模拟登录失效和恢复，其他工作仍可执行。模型与档位来自实际目录，失效选项保留并禁止静默保存。重复修改配置时保留原稿、当前修订和待提交内容。工作区验证跟进、提醒、纠正、目标版本、收窄目录、授权提议、暂停、终止、按成员和目标分会话，以及显式停止和重新启动宿主。
- **取景后的调整。** 按画板修正群卡间距、跨群连线与实际收发方向、长名称换行、顶栏避让、聚焦后的画布位置、分栏看板、原帖回复曲线和各层返回。超长目标名原来溢出列表，已按自然断行处理，详情标题保留两行高度，可滚动查看全文。停止任务、暂停或终止目标、撤销源码目录、正常换钥和停止宿主均在触发位置展示确认。将窗口改为 720 × 540，再改变目标修订，验证确认仍提交原修订，被拒后保留草稿。
- **消息和媒体。** 核对回执、原消息定位、回复、纠正、引用、暂存、撤回、逐件失败和大小上限。媒体状态分别来自原件、交付回执和具名分析结果。已受理的音频元数据不能算作传过音频。修正旧断言后，`cargo test --offline --locked --test recovery` 的 22 项通过，检查了原始音频未进入模型输入、下一位成员没有收到该音频引用。演练录屏的下载文件与原件逐字节一致。
- **观测与研究。** 群、成员、跨群消息、消息板、来龙去脉、成果与证据、能力、版本、用量、标注、释放记录和搜索均从正式查询路径读取。断开临时观测目录后，工作区仍可用，重连按序补读。研究窗口核对三版分配、条件不可比、跨轮结果和领域迁移。R3 是通过正式发布接口构造的隔离匿名阶段，日常批量盲评完成后才公开，截图没有向窗口提供未公开原题。
- **用量。** 两个窗口共用按回执归集的数据，保留订阅内、缺报和计价三种情况。修正原来只取 31 天造成的上期少算。新增用例在修复前漏掉 45 天前的回执，修复后查到 1 条，75 天前的用量只进入历史累计。用 `cargo test --locked --offline --test observer`、`TZ=Asia/Kathmandu cargo test --locked --offline --test observer meter_includes_previous` 核对非整小时时区。桌面另用空库追加五个模型、两个账号的历史样本，30 天共 149 次尝试，上期 $1.25。检查同模型颜色、花费和 Token 的堆叠、缓存折算依据、图例、指针悬停合计、提示不挡柱形和使用者定位。没有单价依据时保留缓存读取量。金额仅为本机估算。

#### 桌面负载与构建

- **窗口。** 每次取景保存实际元素边界和原始 PNG。复核 1280 × 800、1600 × 1000 和 1920 × 1080 共 248 次，分别 79、90、79 次。中档另含打包应用 4 次与交接 7 次。三档顶栏相邻区域的最小间距分别为 15、42、202 像素。没有群卡重叠和额外横向裁切。可平移的画布、输入及原生媒体按各自的滚动方式检查。
- **图形和断线。** 在 `desktop/` 执行 `node scripts/measure-network.mjs`。开发版 Electron 45.6.1，独立宿主、临时历史数据和离线客户端。最大一档 1,007 群、7,044 名成员、12,072 条群消息、1 条人类消息，汇总为 4,025 条边。1440 × 900 窗口，首屏含建索引 1,992.01 毫秒。120 次滚轮输入，119 个绘制间隔的中位数为 17.9 毫秒，P95 为 21 毫秒。强制 WebGL 上下文丢失后 45.88 毫秒重绘，探针像素数恢复到 30,129。宿主停止后 1,382 毫秒显示离线，重启后 7,908.71 毫秒同步新增记录。最终积压、缺失和未知均为 0。保留三轮原始计数，这些结果只代表本机本次运行。
- **离线全量。** 在 `e0d/` 依次执行 `cargo fmt --all -- --check`、`cargo clippy --all-targets --offline --locked -- -D warnings`、`cargo build --bin e0d --locked --offline`、`cargo test --locked --offline --no-fail-fast --quiet`。在 `desktop/` 执行 `npm run check`、`npm run build`、`./node_modules/.bin/tsc --noEmit --noUnusedLocals --noUnusedParameters`、`./node_modules/.bin/tsx --test --test-concurrency=2 tests/*.test.ts`。首次全量暴露音频交付口径、订阅用量和长标题问题。修正并扩充共享用量查询后，宿主 202 项通过、12 项忽略，桌面 112 项通过。再增加确认时修订已变化的用例，桌面全量 113 项通过。修复系统验证取消流程后再次执行桌面全量，116 项通过，0 项跳过。上面的截图、负载、换版和硬件能力探测另计。
- **应用包。** 用临时索引执行 `git write-tree`、`git archive "$tree" e0d desktop`，导出 254 份文件，在隔离 Git 仓库构建临时提交 `ce770326f4b92888`。在 `desktop/` 执行 `npm run package`、`codesign --verify --strict --deep "$candidate"`、`codesign --verify --strict "$candidate/Contents/Resources/runtime/e0-presence"`、`node --no-warnings scripts/verify-upgrade.mjs`。签名为本机临时签名。禁用系统 Git 后仍能建仓，核心群 7 名成员，缺少两个客户端时均正确报告。隔离交接 `4a46f00f3ba85d2b` → `cade247d67b57c51`，同号收件、到期提醒各 1 次，模型受理 0 次。候选 `source_hash` 前缀 `30e09df0caec04cc`，`desktop_hash` 前缀 `59c9db71018e6d8a`。用 `git ls-files -s -- e0d desktop` 比较两个仓库，254 份文件的标识、路径与模式均相同。
- 用 `E0_SCREENS="$shots/packed-actual" ./node_modules/.bin/tsx tests/package-screens.ts "$candidate"` 真正打开隔离签名包。在 A1、A5、O1、R4 核对首次使用、工作区、观测区、研究区。核实宿主和窗口从包内载入，业务消息 0 条。另在修复签名程序清理后用等价的新目录取景，和原取景版 `6611b7f3cc895e3d` 逐个比较 `app/dist` 文件，仅主进程 `main.cjs` 变化。用 `magick compare -metric AE` 比较前后两次实屏，A1、A5、R4 差异 0 像素，O1 差异 208 像素，均在左下角的同步时刻数字内。辅助程序 `check` 返回安全隔区、机主验证与 Touch ID 可用。执行 `e0d replay reminder.comma` 得到本机处理 1 次。
- **个人数据。** 用 Python `sqlite3.Connection.backup` 复制个人库，另复制配置和索引。用 `sandbox-exec` 禁止联网、访问原库和个人安装，运行候选的 `e0d serve --data "$state"`、`e0d rpc view.read --data "$state"`。`PRAGMA user_version` 从 2 升至 6，原 69 条事件、7 名成员、10 条消息、5 个任务、1 份设置、1 份修订逐行相同。迁移后 1 个核心群、1 个服务群、预设目标「改进 e0」。观测核对 82/82，差异、缺失、未核对、积压均为 0，无会话、派发和真实订阅。个人安装保留在 M1。
- **带旧消息启动桌面。** 在本轮私有目录从 `tests/package-screens.ts` 派生一次性核对脚本，改用相同备份方式创建的临时目录，去掉取景与正文输出。执行 `desktop/node_modules/.bin/tsx "$snapshot/desktop/organic.mts" "$candidate"`。用 `HOME`、`CFFIXED_USER_HOME`、`TMPDIR` 绑定临时路径，核实 `app.isPackaged`、`app.getPath('userData')` 和 `process.resourcesPath`。从总对话读取 10 个带 `data-message` 的消息节点，编号与 `view.read` 一一匹配，10 个正文均非空。观测窗口查询 2 群。结束时仍为 10 条消息，0 个会话、派发和模型尝试。不保存个人对话截图和正文。

#### 真人验证与取消

**2026 年 12 月 28 日补验通过。** 本人在两份独立空库中完成 4 次系统验证。验证方式由本人逐轮确认。宿主的验签结果、密钥代次和 `approval.key_changed` 事件数分别核对，未从签名或传感器状态推测输入方式。逐步记录 中的时间为 UTC，步骤时间取自首次读到该代次的时刻。

| 系统窗口 | 在 `desktop/` 运行的命令 | 结果 |
|---|---|---|
| W9 · Touch ID | `./node_modules/.bin/tsx tests/presence.live.ts` | 09:34:39–09:35:02，退出码 0。本人三次均使用指纹。首次登记为第 1 代。凭恢复码登记第 2 代，原来唯一挂起的联网提议作废，新恢复码与原码不同。用第 2 代密钥签署正常换钥，登记第 3 代。变更事件依次累计 1、2、3 条 |
| W10 · Mac 登录密码 | `./node_modules/.bin/tsx tests/presence.live.ts --enroll-only` | 09:36:59–09:37:25，退出码 0。本人在同一台有 Touch ID 的 Mac 上选择登录密码。使用另一份空库，只做首次登记，第 1 代、1 条变更事件。没有传感器时的自动切换尚未实测 |

- **签名链。** 本次使用 `63608f4` 的开发版 Electron、调试版 e0d 和真实安全隔区，模型客户端使用离线替身。执行 `codesign --verify --strict dist/e0-presence`、`codesign --verify --strict --deep "release/e0 Next.app"` 和 `cmp dist/e0-presence "release/e0 Next.app/Contents/Resources/runtime/e0-presence"` 均通过。两份辅助程序的 `shasum -a 256` 均为 `5792d2d5631c6bd4167fc78d03bd7e4e4ecf4bcbc7cef55073acd788b1e2b88b`。恢复使用同一台 Mac 新生成的第二把安全隔区密钥模拟换芯片。
- **一次显示和清理。** 两轮都核对了恢复码格式、未勾选保存前不能完成、关面板后重新打开不再显示。递归扫描各自应用数据目录中的普通文件，未发现本轮发放的完整恢复码。检查结束后两份临时库、密钥引用和辅助进程均已清理。个人安装、个人密钥和授权未变。真实订阅 0 次。错误恢复码、限速、旧码复用和签名重放仍以 M5 的隔离试验为据。
- **初次尝试。** 在 `desktop/` 用 `codesign --verify --strict dist/e0-presence` 后执行 `./node_modules/.bin/tsx tests/presence.live.ts`。真实安全隔区程序已启动。首次登记等待本人完成系统验证 120 秒后超时，进程退出码 1。临时库密钥代次仍是 0，未收到成功登记回执，没有进入恢复和轮换步骤。脚本删除了临时数据目录。W9 和 W10 不以模拟图片代替。
- 超时清理时发现辅助程序还在等待。核对其进程号、文件路径和父进程后终止了这一条残留进程。增加隔离回归用例，在修复前复现应用退出后辅助程序未结束。修复后，工作区关闭、重载或渲染进程异常退出时中止本窗口发起的签名。应用退出时先清理未登记密钥再结束。已经投递的登记请求仍以宿主回执为准。
- 运行 `./node_modules/.bin/tsx --test --test-name-pattern="重载发起验证|系统验证期间" tests/workspace.test.ts`，3 项通过。分别在关闭工作区、退出应用时核对软件签名程序收到终止信号、未登记的密钥已删除、公钥代次为 0。在已有密钥下重载窗口，原密钥和挂起提议均保留，联网权限没有放宽。取消和正常轮换的用例均未操作个人密钥。修复后的取消流程只在签名替身上核对。

#### 真机补验后的回归检查

- 在 `e0d/` 执行 `cargo fmt --all -- --check`、`cargo clippy --all-targets --offline --locked -- -D warnings` 和 `cargo test --locked --offline --no-fail-fast --quiet`。格式和 Clippy 通过，202 项通过、12 项忽略。
- 在 `desktop/` 执行 `npm run check`、`./node_modules/.bin/tsc --noEmit --noUnusedLocals --noUnusedParameters`、`npm run build`，均通过。用 `./node_modules/.bin/tsx --test --test-name-pattern="单独核对一次系统验证|离线桌面登记" tests/workspace.test.ts` 复核完整流程和单次登记，2 项通过。单次登记使用离线签名替身，核实只保留一把密钥、没有提议或轮换、联网授权未变。
- `./node_modules/.bin/tsx --test --test-concurrency=2 tests/*.test.ts` 全量首跑 117 项，116 项通过。唯一失败是 `evaluator-host.test.ts` 中的只读连接准备查询时收到 `database is locked`。只给此测试的只读连接设置 `PRAGMA busy_timeout=3000`，保留原断言。随后连续 3 次执行 `./node_modules/.bin/tsx --test tests/evaluator-host.test.ts` 均通过，再次执行 `npm run check` 通过。没有重跑已通过的 116 项。
- 重新读取 W9 和 W10 的设计参照，校验原图摘要后把真机记录和说明写入对照页。当时断网遍历 58 屏，核对 138 张图、真机记录、两轮密钥代次、切换设计稿与并排模式、375 像素宽度下的显示。与 `63608f4` 比较，图像、几何数据和其余 56 屏条目保持不变。

#### 更新、恢复与自动回退

下列命令从仓库根目录执行。`app` 只作为原版输入，`candidate` 为上面的 M7 候选，`fault` 为仅在临时源码副本还原提醒标点故障的应用。`debug` 指与候选同一份源码单独编译的调试程序。每次运行都会创建独立目录，检查和故障注入只操作副本。

```sh
node --no-warnings desktop/scripts/upgrade-check.mjs "$app" "$candidate"
export E0_GIT_SHA256=$(shasum -a 256 "$fault/Contents/Resources/runtime/git/bin/git" | cut -d' ' -f1)
(cd "$snapshot/e0d" && cargo build --bin e0d --locked --offline)
unset E0_GIT_SHA256
node --no-warnings desktop/scripts/upgrade-check.mjs "$fault" "$candidate" "$debug"
E0_SCREENS="$shots/handoff-actual" node --no-warnings desktop/scripts/verify-improvement.mjs --offline "$fault" --inject-rollback
```

- **跨版和同版交接。** 首次复用旧脚本，M7 拦住未签名候选，未到数据格式检查。更新脚本后，先单独核对未签名的内核变更会被拒绝。仅在新建的空库模拟首次登记软件公钥，逐个用 `approval.propose`、`approval.detail`、`approval.confirm` 签署清单，核对版本、内容和签名。没有直接写入许可。首轮调试包缺少同包 Git 绑定，重新按实际摘要编译。两轮脚本最终均退出 0。M1 跨格式交接位置 21，带签名的旧包也因格式不兼容被阻止回读。两份 M7 包交接位置 35。桌面占用和不兼容包均未停止原实例。交换后只中断临时升级进程，恢复时未重复领取。交换后破坏桥接文件触发原子回退，任务、提醒和同号收件保持一致。
- **在途工作。** 两个替身长回合分别只受理 1 次。在原工作进行时重新打开桌面，原工作完成，换版取消并恢复领取。再次交接时，长回合在旧宿主完成，切换中收到的新任务先排队再由新构建处理。实际应用清单、收件、交接和签名核对均走正式路径。
- **自动采用与复发。** 隔离运行 `IM-7830bb1587244f4b`，软件签名只模拟一次指定源码目录，修复提交使用替身。两群分别处理，旧问题、正常样本、历史回放独立执行，实际构建和交接 `004fbaf6f3baf145` → `be1ad4989f79546b`。换版后同类任务 1/1 由本机接手，复发 0 次。另在停机副本注入一次同类复发信号，宿主自动从原提交重建，回切到 `1b2c61876aed175a`。原始提醒在旧版再次未接手。两群与工作树均已清理。以上复测不计入 M6 的真实订阅记录。

#### 架构新增四项与证据边界

| 核对项 | 取证和结果 |
|---|---|
| 核心群负载 | M3 的 Codex、Claude 各 3 次真实低档业务回合、1 次原生压缩，核对并行、重启续接、原号压缩和逐目标删除。分管及回投用隔离队列验证。M4 的错投和漏跟进注入均被独立检查者发现并生成信号，同时验证超时和冲突。冲突语义识别使用替身，Claude 的派生进程退出仍有权限导致的证据缺口 |
| 服务群边界 | M2 在隔离库实测原文夹带、虚假回执和越权读取均被拒绝，问题群仅收固定字段。M7 实际观测窗口核对服务群、聚类、立项和后续进度。观测可见的记录未作为服务成员上下文 |
| 指纹确认 | M5 软件 P-256 端到端核对五类未签名不写入，伪造、重放、调包、旧钥、错误恢复码和限速中恢复均被拒。收窄直接生效。无恢复码时普通工作继续。恢复使待签提议与旧码失效，正常轮换保留原码。M7 复测一次显示、关闭后重开、数据目录扫描和签名换版。真机补验通过。本人用 Touch ID 登记、恢复、轮换，并在第二份空库用 Mac 登录密码登记。未在无传感器的 Mac 上测试自动切换 |
| 自我改进 | M6 用实际失败信号、真实 Codex 修复和独立复跑完成换版。M7 用隔离故障和替身修复复验，实际重建和回切，W24 及 O13 可查看现场。目录授权是软件签名，未改个人授权。样本尚不足以判断长期趋势 |

M7 真实订阅调用 0 次。已另列 M3 和 M6 的实际调用、计量和证据限制。包、界面、系统能力和数据库均在这台 Mac 核对，未在另一台无开发环境的 Mac 上实测。

## 2026-12-28　产品更名与本机 Code Mode

程序提交 `9ce587d`。详见[版本、对照数据与证据边界](evidence/code-mode/验收.md)及[逐回合用量](evidence/code-mode/usage.json)。仅保留计量字段、场景序号和成功判定，不附会话号、原始载荷、密钥或个人库。

| 核对 | 实际执行和结果 |
|---|---|
| 名称和文档 | 标题、窗口、菜单、通知、首次使用、确认面板、辅助程序、版本行和宿主改用 e0。包名、程序标识和数据根分别为 e0.app、local.e0 和 Application Support/e0。架构文件及插图改名。方案、设计稿、图谱和 output 未改动。设计稿首页与基线提交完全一致，旧只读摘要中的设计稿校验值早于设计方的同步提交，未自行重写该摘要。 |
| Rust | 在 e0d 执行 `cargo fmt --check`、`cargo clippy --offline --all-targets -- -D warnings` 和 `cargo test --offline --no-fail-fast`。全量 204 项通过、1 项时序失败、12 项忽略。停用后等待独立的 member.cleaned 回执再断言会话和笔记已清理，`cargo test --offline --test host -- --test-threads=3` 9 项通过，3 项真实验收忽略。新增端到端 `cargo test --offline --test host both_clients_audit_each_code_mode_step` 通过。合计 206 个不同离线测试通过，格式和 Clippy 复查通过。 |
| 桌面 | 在 desktop 先 `node scripts/build.mjs`，再 `npm run check`、`npm test`。全量 118 项中 116 通过，包清单断言和一次首窗提前关闭失败。清单加入编排程序和沙箱扩展，补测内存及无限循环。刷新构建后分别 `node_modules/.bin/tsx --test tests/claude-bridge.test.ts`、`node_modules/.bin/tsx --test tests/workspace.test.ts`，两文件各 9 项全部通过。未复现首窗提前关闭。 |
| 授权和隔离 | `cargo test --offline --test ensemble code_mode_` 在独立 SQLite 库实测原文、留言、伪造身份、递归、越权、重复请求、暂停及取消。双客户端端到端使用协议替身，实际宿主、官方 SDK 和隔离执行器，逐条查到两条成功、一条拒绝。单独验证执行器不可用时保留直调。原生外接工具放行由既有离线测试覆盖，未做真实浏览器操作。 |
| 安装验收 | `CARGO_NET_OFFLINE=true node scripts/package.mjs`、`codesign --verify --strict --deep`，在隔离用户目录用 `tsx tests/package-screens.ts` 打开首次使用、工作区、观测区、研究区，业务消息为零。关窗时出现一次 Broken pipe 日志，取景和断言已完成。签名包内独立编排进程通过两条各 50 万字符的管道数据，返回和为 3 的汇总，未返回中间正文。 |
| 迁移 | 旧版只识别原标识。单独从已安装的 2222e81 导出只增加新包名和标识识别的过渡包。两次 `node scripts/upgrade-check.mjs` 用隔离库与软件签名替身验证占用、拒绝无签名和不兼容包、同卷交换、保留数据。第一段还验证中断恢复与损坏回退，第二段验证拒绝旧标识。个人库由本人分别签名，两次用 `e0d upgrade --data … --app … --candidate …` 交接。停服后迁移目录，重定位 12 条群路径及 3 条成果路径，复核文件摘要，未改历史。迁移前后 25 条消息、24 个任务、3 个原生会话、6,432 条事件和事件链尾一致，quick_check 与外键检查通过。 |
| 运行核实 | 已安装进程出自 ~/Applications/e0.app。正式包 build 前缀 817b414f3610，version.loaded 和 version.desktop 分别为第 6433、6434 条事件。密钥引用核验可用。再次执行 `node scripts/verify-upgrade.mjs` 核对独立空库启动、重启和定时任务只执行一次，此次两端为同一正式构建。 |

## 2026 年 12 月 28 日　桌面使用反馈

12 月 28 日按当日方案验收。研究仍是独立窗口，保留「开始一件事」、当时的对话框宽度、观测区汇总节点和「空」字、「源码目录」、默认冰湖。当前[设计说明](e0-design/设计说明.md)指定正在改动的部分以[12 月 29 日修复方案](e0-design/修复方案-12-29.md)为准，通用规则见[设计规范](e0-design/设计规范.html)，其余界面沿用应用现状。

[逐项前后截图、启动视频和采样帧](evidence/dec28/index.html)可离线查看。[测量记录](evidence/dec28/checks.json)给出各窗口的界面几何、请求次数、事件延迟和连线端点。基线为 `63e18f7` 的独立归档构建。两个版本均在真实 Electron 窗口和独立宿主上运行。每项使用 1280×800、1600×1000、1920×1080 三档窗口，分别使用空库和历史库，共 102 个条目与环境组合。空库从预设目标开始。历史库含 81 轮、405 条总对话消息、长目标名与长成员名、10 个已释放群、2 个在做的群和双客户端回执。实时群、六群穿线、新建目标等操作从对应初态独立开始。取景时使用受控客户端与临时用户目录，未用个人库或真实模型。

| 项目与截图 | 实测范围 |
|---|---|
| [1　观测区](evidence/dec28/index.html#1/history-1280/0) | 主窗口只有一个，抽屉等宽。三档默认高度 624、780、842 px，实测 40%、50%、78%、顶栏下最高高度，收起、重开、四页搜索、对象定位与讨论引用。观测视图无发送接口。研究返回可直接定位能力页 |
| [2　新目标](evidence/dec28/index.html#2/history-1600/0) | 画布、顶栏、全部目标、搜索各建 6 个。核对 v1、原话、附件、空授权、改名、事实、假设和待确认问题，保留原有入口 |
| [3　对话](evidence/dec28/index.html#3/history-1280/0) | 对照宽度均为 560 px。高度 720、920、1000 px，缩到 320 px 后重开保留。核对最近三轮、合并更新、全部折叠、向上分页和最新答复 |
| [4　已释放群](evidence/dec28/index.html#4/history-1600/1) | 两张活动卡，一个角标。查看 12 个群的顺序、释放记录和返回。空库没有占位角标 |
| [5　工作与交流](evidence/dec28/index.html#5/history-1600/0) | 由离线客户端在群真实开工后送入工具开始回执。画布和右卡从宿主记录到更新耗时 96–202 ms。核对悬停、点击、原消息、回复、成员交流、思路展开和观测跳转 |
| [6　摘要与入口](evidence/dec28/index.html#6/history-1280/0) | 三档核心群摘要均有 9 个入口，溢出 0 px。目标、工作群摘要、交接字段、查找、分页与返回通过 |
| [7　花费](evidence/dec28/index.html#7/history-1600/2) | 输入扣除缓存后 2.2M，缓存 98.8M，输出 0.218M。按每百万 8、0.40、40 美元核算为 $65.84，加入 Claude 样本合计 $67.84。工作区、观测区均核对金额及订阅和额外付费分项。折算不代表实际账单 |
| [8　搜索](evidence/dec28/index.html#8/history-1600/2) | 空输入不超过 16 行，搜索「修复」按类型显示数量，每组先显示至多五条。展开同名群，检查帖子与通知合并、最近、单目标范围和独立游标 |
| [9　改进 e0](evidence/dec28/index.html#9/history-1600/0) | 预设目标、问题标题与旧库显示名称，核对重跑任务、保留历史事件原文，编号收在详情 |
| [10　全窗口画布](evidence/dec28/index.html#10/empty-1280/0) | 初始节点在可视范围，舞台与窗口等大，遮罩为 none。平移到距离右、下边缘各 5 px，卡片完全可见且角落可点击 |
| [11　启动](evidence/dec28/index.html#11/history-1920/0) | 结束桌面与宿主后重启，窗口显示起连续取样至少 1.25 秒。原版共 11 帧外框未齐或仍有居中加载。新版首帧已有顶栏、画布、右卡和输入条，228 帧均未复现。视频保留实际时间间隔 |
| [12　外观](evidence/dec28/index.html#12/history-1600/5) | 测试冰湖、无图、四种文件格式、选择时恢复默认、背景与弹层模糊、颜色和透明度。七个位置同步，重启保持 |
| [13　连线](evidence/dec28/index.html#13/history-1600/2) | 常规和六群专项合计 198 条保留连接逐条比对端点。每个历史库旧工作区另有 4 条指向已释放群的线，按第 4 项随卡归档。六群专项没有删线，穿过卡片时悬停和点击都命中卡片。连接层 z-index 为 0 且不响应指针，卡片为 1 |
| [14　目标框](evidence/dec28/index.html#14/history-1600/2) | 工作区与观测区分别量取全景、多行、放大、展开成员时群卡相对目标框四边的距离，核对列宽和跨度 |
| [15　设计规范](evidence/dec28/index.html#15/history-1600/1) | 核对个人页、导航和运行包，产品内已无设计规范入口。通用规则见[独立规范页](e0-design/设计规范.html) |
| [16　节点](evidence/dec28/index.html#16/history-1280/0) | 消息板和已释放群汇总节点的图标均为 40×40 px，文字从 68 px 起，标签与标题顶端对齐，副标题完整 |
| [17　模型账号](evidence/dec28/index.html#17/history-1600/0) | 24 次点击到完整内容后一帧用时 21–37 ms，核对次数没有增加。每组更换两次测试账号，模型面板与个人页现场核对 1762–1812 ms，保留原内容直到结果替换。三条 RPC 的固定时延为 1650、1350、5 ms。旧版接入页用时 2347–3254 ms，模型面板用时 3127–3162 ms，个人页在复用数据时为 21–31 ms，核心群尚无独立入口。该结果衡量离线客户端与真实宿主、界面协作，不代表个人账号网络延迟 |

价格使用 [OpenAI](https://developers.openai.com/api/docs/pricing/) 和 [Anthropic](https://platform.claude.com/docs/en/about-claude/pricing) 发布的标准文本单价。仅把登录状态、套餐、身份摘要、模型信息、额度和检查时间写进账号核对记录。实时额度不延长账号检查的一分钟期限，保存模型与成员开工仍现场核对。

### 首轮候选的补充复验

在首轮候选 `cdf4ba6` 上重现以下边界，用相同的客户端替身和操作验证修正版。图册的「补充复验」单独标注两个版本。各项上方的主对照仍使用原版 `63e18f7`。

- [讨论](evidence/dec28/index.html#1/history-1600/8)与[对话](evidence/dec28/index.html#3/history-1600/0)连在一起核对。带两条引用的讨论草稿中加入文字和一张图片，转到另一个目标的待决定事项，原引用不跟过去。返回、发送，从宿主回读同一段文字、附件名和原引用。另用同毫秒的 65 条交接检查跨轮边界和翻页。
- [直接建立目标](evidence/dec28/index.html#2/history-1600/0)时留空名称。首轮答出「第十项缺少日期，其他条目齐全」，但漏交理解。补交后收到一条原答复，重启后仍只有一条。另测暂停恢复、重放、补交失败、委派、检查、复核和待本人决定。
- [临时标题](evidence/dec28/index.html#6/history-1600/0)分别使用带加粗和标题标记的原话、单行长 JSON 和多行 JSON。首轮候选截断后露出字段名或仅有一个左花括号。修正版先从完整内容中取可读标题，再生成临时名称和任务标题。找不到标题则暂用「新目标」。核对摘要呈现、原件保留和明细展开。另测通知、决策、交付和周用量中的原始字段。
- [自动选型](evidence/dec28/index.html#7/history-1600/2)保留原设置。由真实宿主使用替身的会话与受理回执识别实际型号，忽略过期回执。两处各增加 $65.84，历史库合计 $133.68，空库合计 $65.84。
- [预热期间换账号](evidence/dec28/index.html#17/history-1600/5)时，特意把先前账号的后台查询延长至 5,400 ms。新账号仍用 1,650、1,350、5 ms 延迟。分别核对原记录保持、过时查询停止和新结果到达的时间。独立宿主另测 Codex 启动时五次连点只补查一次，以及 Claude 记录过期时主动换号。

### 隔离复验

从仓库根目录执行以下命令。仅调试版本允许指定测试客户端。每个场景分别新建临时目录。取景用 macOS 窗口编号限定到被测应用，防止录入其他窗口。

```sh
set -eu
root="$(mktemp -d /private/tmp/e0-feedback.XXXXXXXX)"
(cd e0d && cargo build --locked --offline --bin e0d)
cd desktop
npm run check
npm run build
for part in work drawer goals live cross look recheck structured
do
  E0_PART="$part" E0_SCREENS="$root/final-$part" ./node_modules/.bin/tsx --test --test-concurrency=1 tests/feedback-screen.ts
done
E0_ACCOUNT_SCREEN=1 E0_SCREENS="$root/final-account" ./node_modules/.bin/tsx --test --test-concurrency=1 tests/feedback-screen.ts
```

原版另从 `git archive 63e18f7` 建立独立的桌面构建、宿主和历史样本生成器。取景驱动在旧版 desktop 下运行，使用当前测试脚本的绝对路径，`E0_SCREEN_BEFORE=1`，`E0_HISTORY_FIXTURE` 指向按旧版数据格式编译的测试二进制，分别写入同一输出目录的 `before-wire`、`before-cross`、`before-account`。后两组分别增加 `E0_PART=cross`、`E0_ACCOUNT_SCREEN=1`。

补充复验以 `git archive cdf4ba6` 独立构建，测试驱动和客户端使用当前版本。设置 `E0_PART=recheck`、`E0_RECHECK_BASE=1`、`E0_HISTORY_FIXTURE` 与 `E0_SCREENS="$root/rc-recheck"`，不设 `E0_SCREEN_BEFORE`。同样用 `E0_PART=structured` 写入 `$root/rc-structured`，比较拟名前的两种 JSON 输入。在当前 desktop 执行 `node scripts/verify-feedback.mjs "$root"`，核对连线接触的实际卡片、方向、版本间关系、窗口尺寸、启动采样、回执、账号耗时和补充复验结果。

### 提交前回归

首轮候选 `cdf4ba6` 的验证记录如下。

- 在 `e0d/` 依次执行 `cargo fmt --all -- --check`、`cargo clippy --all-targets --locked --offline -- -D warnings` 和 `cargo test --locked --offline --quiet`。启动预热使观测与升级恢复两份测试原有的「客户端日志必须为空」断言失效。改为核对握手与账号、额度、模型查询的请求类型，并比较观测前后日志。重跑这两份文件及被中断的剩余文件后，合计 229 项通过，0 失败，13 项带手动标记。未启用真实订阅用例。
- 在 `desktop/` 执行 `npm run check`、`npm run build`、`./node_modules/.bin/tsx --test --test-concurrency=2 tests/*.test.ts`。15 个测试文件，199 项通过，0 失败，0 跳过。系统验证用临时目录中的软件替身。
- 七组窗口验收各自 6/6 通过。图册离线逐一核对 519 个前后对照场景、793 张图片和 12 段视频，含 178 帧基线和 226 帧新版冷启动取样。重复帧复用同一图像，保留取样时刻。另核对了原有 58 屏、138 张图，历史设计对照不作为本轮外观标准。

复审修正涉及共用的交付、账号核对和计量逻辑，因此重新执行全量。此轮使用的仍是临时用户目录、独立库和离线客户端。

- 宿主依次运行 `cargo fmt --all -- --check`、`cargo build --locked --offline --bin e0d`、`cargo clippy --all-targets --locked --offline -- -D warnings` 和 `cargo test --locked --offline --quiet --no-fail-fast`。26 组共 234 项通过，0 失败。13 项有手动标记，独立进程执行的账号切换子测试只计一次。
- 桌面按前述命令执行 15 个测试文件。首跑 205 项中 183 项通过。21 项画布测试使用的精简数据没有群使命或目标原文，生成摘要时中断了整个画布。仅在画布上补齐缺失文字的空值处理。另 1 项工作区测试仍要求直接显示成果哈希，改为先断言哈希隐藏，再打开「详情」核对完整摘要。保留其余的提交成果、命令回执和原消息验证。
- 重新运行类型检查和构建后，`tests/scene.test.ts` 21 项全部通过，`tests/workspace.test.ts` 9 项全部通过。按测试名逐项核对首次失败清单，合计 205 项通过。有关修正和复验脚本在提交 `1c0a94e`。
- 复审补测单行与多行标题边界后，只调整了人类直接建立目标时的临时名称与任务标题。新增一项测试覆盖单行、多行、代码块、数组、空标题和仅有内部编号的输入，检查原始意图、消息与工作提示逐字一致。重跑 `direct_goal` 7 项及 `direct_goal_repair` 3 项均通过，另通过格式检查、定向 Clippy、桌面类型检查与直接建立目标端到端用例。
- 最终宿主的九组真实窗口各自 6/6 通过。四个入口有记录时均在 21–37 ms 显示，12 次主动换号用时 1762–1812 ms。另六次在后台慢查询期间换号，从首轮候选的 5859–6201 ms 降至 1781–1845 ms。
- 离线逐项打开 17 个条目，检查两库三档共 102 个组合，核对 519 组主对照、66 组补充对照、925 张引用图片和 12 段视频。冷启动按显示窗口起的实际时间取样，原版 178 帧，修正版 228 帧。没有采集操作系统在窗口显示前的合成帧。

## 2026 年 12 月 28 日　补充第 18、19 项

[逐项截图对照](evidence/dec28-usage/index.html)和[原始测量记录](evidence/dec28-usage/checks.json)覆盖历史库和空库起步两种情况。每种库都在 1280 × 800、1600 × 1000、1920 × 1080 操作真实 Electron 应用。原版从 `01f9c28` 的独立归档构建。两版共用相同的取景脚本和离线 CLI。共 108 组场景、216 张截图，抽屉画面取自包含子视图的实际窗口。第 1 至 17 项的验收记录与[原图册](evidence/dec28/index.html)保持独立。

### 18　Claude 额度

- [同一次上报的四个入口](evidence/dec28-usage/index.html#18/history-1280/entry)同时等待一轮成员工作。原有 SDK 和桥接接收离线 CLI 的一条 `rate_limit_event`。从替身写出事件计时，到各窗口显示 29.1% 后的首帧为止。原版四处均未点亮。新版 24 次测量落在 32–86 毫秒。逐处检查文字范围，保证百分数未被截断。
- [首次查看](evidence/dec28-usage/index.html#18/empty-1280/unused)不推算额度。[重新启动](evidence/dec28-usage/index.html#18/history-1600/restart)后同一账号保留读数。[换成另一账号](evidence/dec28-usage/index.html#18/empty-1920/changed)后清除旧额度。按需核对没有调用实验性额度接口。宿主还测了不同身份的迟到事件、先于首次核对到达的事件、只有状态的上报和无效比例。

### 19　本机全部用量

- [顶栏](evidence/dec28-usage/index.html#19/empty-1600/work)和[抽屉](evidence/dec28-usage/index.html#19/history-1600/drawer)同时保持打开，写入临时日志后不切页、不手动刷新。两次写入共测 24 次，从写入开始到新请求数出现耗时 107–1,749 毫秒。逐项核对输入、缓存读取、输出、请求、模型行、图表、今日与 7 天合计。展开后的[明细](evidence/dec28-usage/index.html#19/history-1280/drawer-detail)只显示单价和用量费用明细。
- 成员回执增加 1 个请求、34 Token。临时目录中的同一轮记录不重复计入。另写入的普通日志、压缩帧和子代理多行回复共增加 4 个请求、3,210,000 Token。按现有官方标准单价折算为 14.488 美元，估算金额不代表实际账单。测试另外确认缺价时明确标出模型，金额不补零。

| 假日志中的新增记录 | 输入（含缓存） | 缓存读取 | 输出 | 请求 | 估算美元 |
|---|---:|---:|---:|---:|---:|
| gpt-6.3-astra | 2,000,000 | 1,600,000 | 200,000 | 1 | 11.840 |
| gpt-6.2-sol | 300,000 | 200,000 | 10,000 | 1 | 0.320 |
| claude-sonnet-4-6 | 600,000 | 360,000 | 100,000 | 2 | 2.328 |

- 压缩、归档、保留副本和[删除日志后重启](evidence/dec28-usage/index.html#19/empty-1280/kept)均不改变已收取的用量。独立索引使用私有权限，不保存路径、会话原始编号或正文。[原任务](evidence/dec28-usage/index.html#19/history-1920/tasks)和[订阅窗口](evidence/dec28-usage/index.html#19/history-1920/week)前后读数一致。团队事件游标不变。
- 后台索引测试覆盖普通行、跨压缩帧的半行续读、会话续接、分叉和父子文件乱序到达、迟到的成员工作目录、同一回复补齐读数、旧日志删除、文件被替换、目录链接与硬链接边界、建库瞬间读取和非整点时区。检查临时数据库中没有测试正文、文件名、消息与请求原始编号。
- [历史回填期间](evidence/dec28-usage/index.html#19/empty-1280/indexing)使用约 8.40 GB 解压后的 Codex 日志和 0.66 GB Claude 日志。六次都先收到较新的用量，回填中写入的增量在 909–1,780 毫秒内显示，并在读完第五笔前[打开新目标](evidence/dec28-usage/index.html#19/history-1600/active)。[回填结束](evidence/dec28-usage/index.html#19/history-1920/indexed)时两客户端分别增加 200,000 和 3,000 Token。填充内容可重复压缩，压缩文件实际约 1.20 MB，这组数字不能预测个人日志的建库时长。
- 另一组独立压力测试让 4,096 份无关会话各有 32 笔相同的用量序列，另有一份持续写入的记录。首次实现逐笔查找所有相同读数，110 秒仍未完成。改成每批只查询一次祖先和后代。调试版两次测试均核对到 131,074 笔，重启追加后 131,075 笔。第二次使用桌面 Service 读取顶栏和抽屉，冷启动及重启后合计 32 次，耗时 40–62 毫秒，另行测量界面刷新延迟。

### 隔离复验

在仓库根目录使用离线依赖构建调试宿主与桌面。测试自动生成临时 HOME 和所需数据库，登录、额度与模型调用只走替身。另行测量前，旧版和当前版本各自编译 `feedback` 历史库生成器。在各自的 `desktop` 目录下运行同一份当前测试脚本，旧版另设 `E0_SCREEN_BEFORE=1`，`E0_HISTORY_FIXTURE` 指向旧版生成器的绝对路径。

```sh
root="$(mktemp -d /private/tmp/e0-usage-acceptance.XXXXXXXX)"
(cd e0d && cargo build --offline --locked --bin e0d && cargo test --offline --locked --no-run --test feedback)
cd desktop
npm run check && npm run build
E0_SCREENS="$root/after" ./node_modules/.bin/tsx --test tests/local-usage-screen.ts
E0_LOAD=all E0_SCREENS="$root/after-load" ./node_modules/.bin/tsx --test tests/local-usage-screen.ts
```

### 第 18、19 项提交前回归

- 在 `e0d/` 执行 `cargo fmt --all -- --check`、`cargo build --locked --offline --bin e0d`、`cargo clippy --all-targets --locked --offline -- -D warnings`、`cargo test --locked --offline --quiet --no-fail-fast`。26 组共 249 项通过，0 失败，13 项保留手动标记。独立进程的单项结果仅计一次。未启用真实账号和模型用例。
- 真实窗口回归中发现「接入模型」在已有成功回合时会把额度百分数截成省略号。修复断行后，四个入口都增加文字可见性检查。首次大日志测试只看模型表第一行，在历史库中误判。改为按对应模型名和请求数定位，保留五秒限时并核对最终 Token 合计。
- 离线逐项检查 108 组对照，216 张图片的实际像素、文件摘要、库与场景对应关系全部匹配。放大、前后切换、窄窗和键盘操作通过。原有 58 屏、138 张图当时也已核验通过。
- Rust 完成后，在 `desktop/` 执行 `npm run check`、`npm run build`、`./node_modules/.bin/tsx --test --test-concurrency=2 tests/*.test.ts`。15 个文件、206 项全部通过，0 跳过。系统验证使用软件替身。提交前对照两套源码与测试共 307 份文件，内容与验收时一致。

## 12 月 28 日实屏反馈与模型选择

[界面对照](evidence/dec28-ui/index.html)的第 1 至 16 项按反馈排序。第 17 项是发送按钮，第 18 项是模型和思考深度，第 19 项是收起对话时的画布跳动。编号仅用于这份对照，不改变此前修复方案的编号。每页可切换历史库和空库、1280 × 800、1600 × 1000、1920 × 1080。旧版对照取自 `d157c40` 的界面并保留独立修复的画布定位。动效项单独给出修复前后的原始画面。

所有业务画面均由真实 Electron 与 e0d 在隔离目录生成，客户端、账号和模型列表使用离线替身。历史库包含进行中的群、10 个已释放的群和多轮对话。空库从未建立业务目标的状态开始，两边都加入独立的用量测试记录。空库不伪造历史对话或群的释放记录。207 张实屏截图中有 75 张界面基线、120 张改后界面和 12 张收起对话过程的对照。另附图标总览与从构建产物提取的应用图标。[图片摘要和测量索引](evidence/dec28-ui/checks.json)与各组原始记录一起存放。

| 范围 | 实测 |
|---|---|
| [建立目标](evidence/dec28-ui/index.html#1/history-1280/workspace/both) | 顶栏只有一个「新目标」，空目标占位和列表中的重复按钮已移除。保留搜索直达和「开始一件事」。 |
| [模型账号](evidence/dec28-ui/index.html#2/history-1600/accounts/both) | 账号行保留套餐、可用模型数和额度。重新核对时保留已有值。移除检查格、成功标签和重复计费说明。 |
| [用量与花费](evidence/dec28-ui/index.html#3/history-1280/price/both) | 以 [OpenAI 的价格与型号公告](https://community.openai.com/t/announcing-a-major-price-drop-for-5-6-terra-and-luna-and-fast-mode-for-5-6-sol/1388484)和 [ccusage 的历史映射](https://github.com/ccusage/ccusage/blob/main/docs/guide/codex/index.md)确定 `codex-auto-review` 的参考价格。输入 33,100,000、其中缓存读取 30,253,400、输出 41,900，按每百万 0.20、0.02、1.20 美元折算得 1.22 美元。只有有依据的项目计价，部分金额显示下限。合计行在六组尺寸下均完整可见。另在 1280 × 800 的历史样本复查两处用量面板，追加后分别用 1,574 与 1,165 毫秒显示。 |
| [团队抽屉](evidence/dec28-ui/index.html#6/history-1920/team/both) | 头部保留四个页签和时间范围。详情宽度由 28.1%、25.2%、21.0% 统一到窗口的 44%。[已释放的群](evidence/dec28-ui/index.html#5/history-1280/released/both)直接进入清单，右边展示工作、交付和释放记录，切换第五条后可以返回原目标。 |
| [控件](evidence/dec28-ui/index.html#12/history-1280/picker/after) | 7 位成员有 7 种背景与图标色。筛选菜单在实机展开后用键盘选择，结果为一位成员。核对可见控件的边框、下划线、隐藏滚动条和输入焦点。引用提示在悬停返回后立即可见。历史库中 12 行回复状态的右边缘一致。 |
| [图标和发送按钮](evidence/dec28-ui/index.html#17/history-1280/chat/both) | 独立渲染 109 个操作图标和 e0 标志，未发现路径报错或超出视框。发送按键 36 像素，图标从 17 增至 23 像素。空白时禁用，输入草稿后颜色加深并启用。 |
| [模型与思考深度](evidence/dec28-ui/index.html#18/history-1280/effort/both) | 参考 [Orca 的模型选择器](https://github.com/stablyai/orca/blob/3e914bf4dccfeee4ee3e1a89ab8a5d93ff0e049d/src/renderer/src/components/agent/AgentModelPickerSetup.tsx)。切换客户端、搜索、键盘换档及保存后回读通过。隔离宿主的配置为 `codex / gpt-6.3-astra / high`。面板 649 像素高，列表独立滚动 154 像素，外框未发生溢出。 |
| [收起对话](evidence/dec28-ui/index.html#19/history-1280/collapse/both) | 六组原版的最大偏移为 92.7 至 262.2 像素。修复后 1,705 帧位置变化为零。整合界面后的另一次采样共 338 帧，每组画布变换矩阵均保持不变。输入条的回弹动效保留。 |

### 复验方法

在仓库根目录执行下列命令。脚本为六组界面各建临时目录，只截取隔离测试窗口。用 `E0_PICK` 指定单组，例如 `history-1280`。旧版需从独立的旧构建目录启动同一份测试，并设置 `E0_SCREEN_BEFORE=1`。原始屏幕结果包含各自的 `checks.json`。

```sh
root=$(mktemp -d /private/tmp/e0-interface-XXXXXX)
(cd e0d && cargo build --locked --offline --bin e0d)
(cd desktop && npm run check && npm run build && E0_SCREENS="$root" ./node_modules/.bin/tsx --test tests/interface-screen.ts)
```

### 本轮回归

- 在 `e0d/` 依次核对格式、构建、Clippy，并执行一次 `cargo test --locked --offline --quiet --no-fail-fast`。26 组共 250 项通过、0 失败，13 项保留手动标记。子进程单独复核的项目只计一次。
- 在 `desktop/` 执行 `npm run check`、`npm run build` 和一次 `./node_modules/.bin/tsx --test --test-concurrency=2 tests/*.test.ts`。15 个文件共 209 项，首轮通过 204 项。5 项仍在匹配已移除的「已连接」徽标、旧图标的路径坐标、抽屉顶部的旧搜索按钮或思考档位尾部的英文原值。
- 相应断言改为核对真实账号摘要、验证图标、键盘打开团队搜索、档位的中文显示和选中状态。只复跑这 4 个文件。卡片、渲染、研究 79 项和工作区 9 项全部通过，合并结果为 209 项通过、0 跳过。再次核对类型和 313 份代码与测试文件，全量启动后仅变动上述 4 份测试。
- [图片与测量索引](evidence/dec28-ui/checks.json)中的 209 个文件逐一核对摘要，207 张实屏尺寸均匹配。验收页面在宽 390、1280 和 1920 像素下核对了首屏，全部 354 组可选画面均可达，另核对并排查看、键盘切换、原图放大和关闭。

## 12 月 28 日　统一命令沙箱与按目标授权运行环境

- Codex 0.180.0 用实验性的 `exec-server --listen stdio` 承接原生命令和补丁。与旧版命名权限做固定响应对照，两边均可写工作区、拒绝越界、可用外接工具，首次请求的工具定义均为 6,499 字节。新版禁止选择本地执行器。未更换工具，未据此推断模型质量或用量变化。
- Claude 的命令前缀也会作用于外接工具，改由 `PreToolUse` 只包装前后台 Bash。两家各一次真实小模型回合均在工作区写入成功，越权写入失败，沙箱外 Code Mode 返回 42。
- 模拟器与 Docker 默认关闭，按目标确认后分别可用，关闭无需签名。实测到模拟器服务查询，本机没有 iOS 运行时。研究区与改进复跑保持离线。
- 截屏、启动外部应用和受保护目录访问均被拒。调试初期 Chrome 和 env 各生成一份诊断，修正后 Chrome、Electron 及浏览器套件验收期间没有新增报告。Rust、桌面回归和类型检查通过。

在无客户端沙箱的 macOS 桌面会话中复验，以下命令不调用真实模型。
```sh
(cd desktop && node scripts/build.mjs && npm run check)
(cd e0d && cargo test --locked --offline --lib kernel::sandbox::tests:: -- --include-ignored --test-threads=1)
```

复审后，授权按整份替换，关闭也检查目录。已删除超额授权，研究区核对实际订阅回执。沙箱在宿主启动时自检一次，模拟失败后未派发回合。可用 `(cd e0d && cargo test --locked --offline --test kernel --test study)` 复验授权与研究区。

## 12 月 29 日　T4 退役旧库兼容逻辑并统一关注保护路径

- 正式库副本为第 7 版。未发现残留队列、缺表、过期接手登记或早期迁移残留，关注任务没有混入其他类型的工作，带成果的复核请求均有归档路径。空库和正式库副本均通过宿主握手与一致性检查，副本已删除。
- 关注和命令沙箱共用受保护路径。凭据文件及其链接在生成确认卡前被拒绝，普通文件仍可确认并核对。已结束的关注不可重开为可写工作。
- 复验使用本机临时数据和客户端替身，在仓库根目录依次执行。

```sh
(cd desktop && npm run check && npm run build)
(cd e0d && cargo build --locked --offline --bin e0d && cargo test --locked --offline --no-fail-fast -- --test-threads=2)
(cd desktop && ./node_modules/.bin/tsx --test --test-concurrency=1 tests/*.test.ts)
```

## 12 月 29 日　任务结算与成员暂停恢复（T1）

暂停中断保留先例，恢复时只接续已核对的工作，未决操作不重放。停用只使对应工作失败。任务终态统一结算，隔离库未发现状态与事件不符或同一修订重复结算。监控故事线以本次领取后的任务结果为准，单项工作失败不会提前唤醒观察阶段。

使用替身复验
```sh
(cd e0d && cargo test --locked --offline --lib queue::tests:: && cargo test --locked --offline --test recovery --test direct_goal)
(cd e0d && cargo test --locked --offline --lib observation_wakes_only_after_the_whole_task_fails)
(cd desktop && npm run check && npm run build && ./node_modules/.bin/tsx --test --test-name-pattern=任务故事线 tests/monitor-renderer.test.ts)
```

## 12 月 29 日　复核摘要移出写事务（T2）

- 复核请求、修正后的重验、提交复核与引用复核的群记忆和回复都在写事务外读取工作树。仍只排除 `.git`。在隔离宿主复核 2 GB 工作树时，另一个连接在请求和提交阶段均在一秒内写入。
- 写锁等待期间改写嵌套文件后，复核记为过期、结论未知。换修订或切换工作树会拒绝派发，相同内容不误判为过期。

```sh
(cd e0d && cargo test --locked --offline --test ensemble --test repair --test board --test capabilities --test environment)
```

## 12 月 29 日　切换对话和恢复工作区窗口

- 总对话和目标对话切换时，两侧面板保持可见，画布保留原位和手动缩放。慢读、快速连点和定位失败时，草稿与发送目标仍对应各自的对话。
- 关闭最后一个工作区或退出应用后，在上一次的屏幕位置按普通窗口大小重开。模拟原位置移出屏幕时，窗口回到可见区域。研究窗口独立。
- 用空库和历史库在三档尺寸切换对话，平移缩放后再切换，将窗口移到副屏，分别关窗重开、退出重启。

```sh
(cd e0d && cargo build --locked --offline --bin e0d)
(cd desktop && npm run check && npm run build)
(cd desktop && ./node_modules/.bin/tsx --test --test-concurrency=1 tests/feedback.test.ts tests/renderer.test.ts tests/scene.test.ts)
```

## 12 月 29 日　手机访问与实时动态（第 20 至 25 条）

- 隔离宿主、Electron、移动视口和虚拟验证器通过配对与撤销、双端确认、提醒分流、回执同步、离线补读和画布边界验收。双窗口用例定位到隐藏群卡后，改为在对话正文核对答复，已重跑通过。
- 保留已安装版的窗口位置、对话和草稿切换行为。关闭右卡时清除占用宽度，复测连续开合时的画布位置。另在隔离库核对配置、源码目录与内核差异的手机签名及重放拒绝。
- 当时的手机入口、签名、模型和推送使用替身。独立签名的 Electron 测试包复现 macOS 首次查询返回 `not-found`，修正后实测代理登记、拉起替身及撤销，重读未重开。电源断言实际申请和释放。蜂窝网络、面容、系统通知、登录重启和合盖留给本人真机验收。

```sh
export PATH="$(dirname "$(node -p process.execPath)"):$PATH"
(cd e0d && cargo fmt --all -- --check && cargo clippy --locked --offline --all-targets -- -D warnings && cargo build --locked --offline --bin e0d && cargo test --locked --offline --no-fail-fast -- --test-threads=2)
(cd desktop && npm run check && npm run build && ./node_modules/.bin/tsx --test --test-concurrency=1 tests/*.test.ts)
(cd desktop && E0_PHONE_SHOTS="$(mktemp -d /private/tmp/e0-phone.XXXXXX)" ./node_modules/.bin/tsx --test tests/phone.test.ts)
(cd desktop && E0_SCREENS="$(mktemp -d /private/tmp/e0-live.XXXXXX)" E0_PICK='^empty-1600$' E0_PART=live ./node_modules/.bin/tsx --test tests/feedback-screen.ts)
```

## 12 月 29 日　登录项和授权说明（第 25、27 条）

- 独立签名的登录助手不包含主程序和图标，换图标后签名保持一致。隔离代理自动恢复异常退出的测试宿主，明确停止后保持停止。未获准时可打开系统设置。
- 核心群先送达说明，离席改发提问，其他群不能直发。隔离 Electron 冷启动、关闭全部窗口后收到提醒均只查权限，点击才申请。拒绝通知后两端都有设置指引。真实网络与系统授权留给机主。

```sh
export PATH="$(dirname "$(node -p process.execPath)"):$PATH"
(cd e0d && cargo build --locked --offline --bin e0d && cargo test --locked --offline --no-fail-fast -- --test-threads=2)
(cd desktop && npm run check && npm run build && ./node_modules/.bin/tsx --test --test-concurrency=1 tests/*.test.ts)
```

## 12 月 29 日　采用黑底神经脉冲 E₀ 图标

- 应用和本人验证窗口使用同一份 ICNS，工作区和手机分别读取其中的 128、512 像素原图。离线复跑导出的图标与常规构建一致。
- 空库及历史库在 1280×800、1600×1000、1920×1080 下实测主窗口、研究窗口与「改进 e0」角标。手机页在隔离浏览器中用两种宽度核对，未连接个人手机。

```sh
(cd e0d && cargo build --locked --offline --bin e0d)
(cd desktop && npm run check && npm run build && ./node_modules/.bin/tsx --test --test-concurrency=1 tests/app.test.ts tests/phone.test.ts)
(cd desktop && npm run package && cmp src/e0.icns release/e0.app/Contents/Resources/e0.icns && cmp src/e0.icns release/e0.app/Contents/Resources/runtime/e0-presence.app/Contents/Resources/e0.icns)
```

## 12 月 29 日　按用途区分按钮与工作区顶栏（第 33 条）

- 工作区、个人外观、观测区、研究窗口和手机共用按钮用途色与焦点环。登录启动助手没有独立窗口，登记提示和权限入口在工作区验收。手机登录页在未认证时独立加载。
- 启动、换版和断线共用正式顶栏。未就绪时禁用操作，连接失败可原地重试。在隔离页面逐个读取可见按钮的实际颜色、描边和内阴影，核对选中、悬停与键盘聚焦。全景和放大目标下，长标题与用量不会遮挡搜索或操作。保留应用原有图标块、卡片与输入框。
- 宿主、桌面与内置转发组件使用临时数据、本地测试组件和模型替身。桌面全量首次两项未在时限内完成，单独重跑工作区文件通过。研究截图和手机链路分开复测，沿用原时限。

```sh
(cd e0d && cargo build --locked --offline --bin e0d && cargo test --locked --offline --no-fail-fast -- --test-threads=2)
(cd desktop && npm run check && npm run build && ./node_modules/.bin/tsx --test --test-concurrency=1 tests/*.test.ts)
(cd desktop && out="$(mktemp -d /private/tmp/e0-buttons.XXXXXX)" && for t in screens teams-screens observer-screens feedback-screen research-host.test renderer.test phone.test; do
  mkdir -p "$out/$t" && E0_SCREENS="$out/$t" E0_PHONE_SHOTS="$out/$t" E0_PART=look E0_PICK='^empty-1600$' ./node_modules/.bin/tsx --test "tests/$t.ts" || exit 1
done)
```

## 12 月 29 日　窗口、画布与自选背景

- 按[方案第 28 至 32 条](e0-design/修复方案-12-29.md)，用初始工作区、多目标和单目标 15 群三组隔离数据验收五档窗口。抽屉、研究窗口和弹层随窗口缩放。右卡默认三分之一，另在 2560×1050 核对五分之二。
- 右卡开合和改宽均保持群卡原位。直接点开会被遮挡的群时只横移。与 [Mac 样稿](e0-design/live.html) 并排核对人类卡、间距和连线，逐帧检查收发方向与恢复静止。
- 个人页、登录设置、停止与重启统一称宿主。连续更换不同大小的 JPG、HEIC 和 PNG，核对实际背景、预览、抽屉与研究窗口，重启保留最后一张图。
- 设计规则见[独立规范页](e0-design/设计规范.html)。已移除依赖旧画板的比对脚本，保留真实窗口测试。

```sh
(cd e0d && cargo build --locked --offline --bin e0d && cargo test --offline --locked --jobs 2 --no-fail-fast -- --test-threads=3)
(cd desktop && npm run check && npm run build && E0_BACKGROUND_TEST=1 ./node_modules/.bin/tsx --test --test-concurrency=1 tests/*.test.ts)
```

## 12 月 29 日　右卡与目标标题

- 冰湖和深色两份隔离工作区复验五档窗口。右卡顶部固定，对话收起、展开和调低时底边均与右卡齐平。成员短卡与个人长卡等高，长内容在卡内滚动。
- 「改进 e0」标题改为浅色实底。打开个人卡和选中目标时，标题、状态与说明保持清晰。核对原有群卡聚焦效果和画布位置。

```sh
(cd desktop && npm run check && npm run build && ./node_modules/.bin/tsx --test --test-name-pattern='右卡高度不随|改进 e0 标题|打开、加宽' tests/renderer.test.ts)
```

## 12 月 29 日　主题、团队抽屉与用量

- 深浅主题在工作区、团队与研究抽屉中同步。标题栏沿用画布背景，恢复默认保留图片与背景色，弹层配色按当前主题预览。六档实窗对照了红绿灯间距、长目标标签、卡片留白和开关状态。
- 「群与成员」先列成员和工作，关系图按需打开。消息板展开时收起同一份摘要。研究从主窗口底部打开，保留独立的只读权限。
- 个人记录显示操作和处理结果。当前「改进 e0」标签可查看实际内容。花费面板与右卡上下对齐，按客户端列出花费。核对进度和两个时段的额度使用隔离账号验证。

```sh
(cd e0d && cargo build --locked --offline --bin e0d && cargo test --locked --offline --jobs 2 --no-fail-fast -- --test-threads=2)
(cd desktop && npm run build && npm run check && E0_BACKGROUND_TEST=1 E0_SCREENS="$(mktemp -d /private/tmp/e0-look.XXXXXXXX)" ./node_modules/.bin/tsx --test --test-concurrency=1 tests/*.test.ts)
```

## 12 月 29 日　手机中转、配对、增量读取和模型出口

- 系统 ssh 只连接本机替身。隔离 Linux 验证安装、更新、网站配置预览与回滚。模拟签发验证账号限制，中转抓取不到业务明文。
- 隔离窗口验证先确认再配对、一次登记直接登录、撤销、提醒与断线补读。首次下载低于 300 KB，复开只取首页和快照。五群每分钟 300 条无关事件时对话页没有新增请求，原连接保活的压缩响应体共 24 字节。
- 匿名回显替身验证 CN、HK、未知地区暂停，US 恢复原回合。真实服务器首次安装、DNS、蜂窝计时、Safari 滚动和系统授权留待本人真机验收。

```sh
(cd e0d && cargo build --locked --offline --bin e0d && cargo test --locked --offline --jobs 2 --no-fail-fast -- --test-threads=2)
(cd desktop/runtime/relay && GOENV=off GOWORK=off GOPROXY=off go test -race -mod=readonly ./...)
(cd desktop && npm run check && npm run build && E0_BACKGROUND_TEST=1 ./node_modules/.bin/tsx --test --test-concurrency=1 tests/*.test.ts)
```

## 12 月 29 日　标题栏、卡片与团队记录的对齐

- 五档独立实窗核对了系统按钮、标志、搜索框和工具栏的中心线。团队同步入口紧跟页签，两张卡片上下对齐，搜索与关系图、标注与提交分别同排。
- 头像、称呼与修改入口合为一行。没有理解正文或待答问题时隐藏入口。变更记录按列表高度分页，保留筛选和阅读位置。查阅与调用记录保留文字内边距。
- 构建、类型检查与相关定向检查通过。仅使用隔离数据及离线替身。桌面整套检查按反馈中止，启动超时的单个用例独立通过。

```sh
(cd desktop && npm run build && npm run check && E0_BACKGROUND_TEST=1 ./node_modules/.bin/tsx --test --test-concurrency=1 --test-name-pattern='目标和群变更|没有理解记录|个人卡分开|团队默认列出|监控断开保留|长标题、长原文|版本表保留|目标入口关联|建立目标后保留|顶栏按实时|真实观测抽屉' tests/{cards,feedback,monitor-renderer,renderer}.test.ts)
```

## 12 月 29 日　回合接续、按需复核与模型页签

- Codex 遇到 `other` 时用原会话接续已确认的进度，连续再错才判失败并附原文。首轮或续跑有未决工具时均标为结果未知。
- 提交计划和完成声明不再派检查者。主动请求仍交给配对检查者，带 `repair` 的修复仍由独立验证者复测。更新生成的能力说明时保留手写内容和旧快照。
- 两个模型页签重开和宿主重启后分别显示各自最近保存的选择，实际使用最后保存的一家。未保存过的页签沿用目录默认值。
- 合入已安装的窗口调整后，启动、换版和连接失败时的工作区按钮按同一版顶栏高度核对。

```sh
(cd e0d && cargo build --locked --offline --bin e0d && cargo test --locked --offline --jobs 2 --no-fail-fast -- --test-threads=2)
(cd desktop/runtime/relay && GOENV=off GOWORK=off GOPROXY=off go test -race -mod=readonly -count=1 ./...)
(cd desktop && npm run check && npm run build && E0_BACKGROUND_TEST=1 ./node_modules/.bin/tsx --test --test-concurrency=2 tests/*.test.ts)
```

## 12 月 29 日　预先配置手机访问与扫码配对

- 在隔离桌面核对了网站配置预览和 DNS 记录的深浅色。等待解析时关闭面板，宿主继续准备。重新打开不申请授权。已配置的 Mac 只点一次「添加手机」即可接通并发起签名，登记本机密钥后会回到手机访问。
- 用替身签名和虚拟通行密钥核对扫码直达对话、重复扫码拒绝、撤销与关闭。正式中转另用真实域名核对了两台权威 DNS、证书和原网站分流。
- 本人已在当前安装版添加手机，桌面截图显示入口已开启、设备已登记，本人反馈实际访问流畅。匿名访问公网首页返回 HTTP 200 和通行密钥登录页，TLS 1.3 证书与 Mac 上的证书一致。
- 本人用 iPhone Chrome 配对并添加到主屏幕后，Chrome 可访问，主屏入口一度提示 iPhone 尚未接入互联网。在 Safari 重新登录后本人反馈恢复。排查时 Mac 通过系统网络库访问首页和全部手机静态资源成功，未能确定当时的失败原因。

```sh
(cd e0d && cargo build --locked --offline --bin e0d)
(cd desktop && npm run check && npm run build && E0_BACKGROUND_TEST=1 ./node_modules/.bin/tsx --test --test-name-pattern='手机访问先配好服务器|手机与 Mac 配对' tests/phone.test.ts)
```

## 12 月 30 日　整体前端第 41 至 51 条

- 在 2560×1050 的隔离工作区核对收件对话、草稿和实际收件。看卡不切换对话，开关面板保持画布原位。双击按现有画布同时容纳核心群与目标框。
- 待决定分组并同步计数，实时只列在做的群。核对搜索入口、研究返回位置、顶栏一次点击、在途优先和连续变更跨页折叠。
- 工作群与核心群分列，目标和子任务状态分开，消息板分别核对主帖、回复与更正、待接手。核对群定义、空成员卡和顶部提示。
- 用替身核对手机访问各阶段、停机和交接期间的换版入口。设置、宿主与版本、手机访问暂在个人卡，不触发系统授权。

```sh
(cd e0d && cargo build --locked --offline --bin e0d && cargo test --locked --offline --jobs 2 --no-fail-fast -- --test-threads=2)
(cd desktop/runtime/relay && GOENV=off GOWORK=off GOPROXY=off go test -race -mod=readonly -count=1 ./...)
(cd desktop && npm run check && npm run build && E0_BACKGROUND_TEST=1 ./node_modules/.bin/tsx --test --test-concurrency=2 tests/*.test.ts)
```

## 12 月 30 日　工作区画布、设置和详情（第 52、53、55 条）

- 第 52 条按 2560×1050 与样稿并排核对空闲与工作中两态。群多时按编制分列，单段曲线、五种联动、双击聚焦和动态原位展开通过。宿主用回执和群消息生成每步内容，单份成果详情不附带其他任务的动态。
- 第 53 条核对设置与个人卡，顶栏、⌘,、⌘K 和二级返回通过。手机进度、登录启动和换版入口用替身验证。
- 第 55 条核对群、成员、本人详情和返回。隔离宿主连续发回执，反复点卡及逐张停留 40 秒，群卡和已开详情位置稳定，动态不互压，成员换行时连线跟随。

```sh
(cd e0d && cargo build --locked --offline --bin e0d && cargo test --locked --offline --jobs 2 --no-fail-fast -- --test-threads=2)
(cd desktop/runtime/relay && GOENV=off GOWORK=off GOPROXY=off go test -race -mod=readonly -count=1 ./...)
(cd desktop && npm run check && npm run build && E0_BACKGROUND_TEST=1 ./node_modules/.bin/tsx --test --test-concurrency=1 tests/*.test.ts)
```

## 12 月 31 日　宿主称呼、用时与流程画布（第 69、70 条）

- 称呼在派发时展开，签署的规范和原话保持原文。旧称呼迁入、重开后读取和桌面、手机的 s / m / h 用时显示已用替身核对。
- 工作区以[画布样稿](e0-design/画布.html)为准。四档窗口的群卡与清单、悬停、返回、归档查找和加减检查、确认规则均通过定向验证。全量由合入方另跑。

```sh
(cd e0d && cargo test --lib checklist::tests::display_name_is_bound_on_dispatch_without_editing_snapshots_or_messages -- --exact)
(cd e0d && cargo test --lib checklist::tests::only_personal_checks_can_be_removed_and_confirmed_rules_follow_the_final_diff -- --exact)
(cd desktop && node scripts/build.mjs && npx tsx --test --test-name-pattern='^(?:流程画布在四种窗口完整显示四群、十步和宿主进度，清单在右侧打开|事名悬停联动成员、群和宿主，已结束按原话或回收群名搜索，问答只走四步|清单逐项增删和确认同类规则，取消不落库，返回保留左栏)$' tests/cards.test.ts)
```

## 12 月 31 日　换版后能力说明新旧并存

- 换到 5c9c2df 后，宿主刷新核心群能力段时没有认出改写过的旧句，协调者、工程师和研究者同时保留新旧两句，例如旧的「按预期结果与依据委派」和新的「先开始工作，再按 item_id 委派」。补登 10 条旧句为退役，线上规范已改用新版生成的能力段。

```sh
(cd e0d && cargo test --test ensemble capability_upgrade_preserves_other_sections_manual_lines_drafts_and_inflight_snapshot -- --exact)
```

## 12 月 31 日　弹窗慢、画布消失和换版后登录项失效

- 对话和群卡读取慢：同任务的回执被逐条拿去和投递比对，总规划一次读 1.7 s。改成先算出本页回复再取回执，同一份数据 30 ms。
- 核心群、群、成员和个人的卡片浮在画布右侧，画布照常显示。「在做」一行不再撑出卡外，设置只留一个箭头，来源入口回到首页卡内。
- 启动代理是临时签名，系统只放行登记时那一份程序，换版后反复退出。现在仍开启的在换版后按新程序重新登记一次。

```sh
(cd e0d && cargo test --test view)
(cd desktop && node scripts/build.mjs && npx tsx --test tests/cards.test.ts tests/renderer.test.ts tests/phone.test.ts tests/feedback.test.ts)
```

## 12 月 31 日　自我改进并入清单流程（第 71 条）

- 替身验证了从 e0 的 main 建清单、同版复现与独立验证、合批推送和换版确认。受保护的改动须签名，复发时只撤销原修复的合并节点，原问题重新打开。旧库未结束的改进作废，关联待签提议撤回。
- 修复和回退都按[画布样稿](e0-design/画布.html)展示十格和四组清单。第 1 步为「宿主立项」，第 6 步画斜纹。问题卡能打开在办和跨天回收的清单，人工委托仍显示回复。

```sh
(cd e0d && cargo test --lib checklist::tests::improvement_starts_one_host_list_from_main_and_yields_to_people -- --exact)
(cd e0d && cargo test --lib checklist::tests::improvement_rejects_a_passing_baseline_and_returns_to_the_engineer -- --exact)
(cd e0d && cargo test --lib checklist::tests::improvement_batches_with_human_work_and_releases_without_a_reply -- --exact)
(cd e0d && cargo test --lib checklist::tests::improvement_kernel_change_requires_signature_for_the_pushed_batch -- --exact)
(cd e0d && cargo test --lib checklist::tests::improvement_recurrence_reverts_only_the_repair_on_remote_main -- --exact)
(cd e0d && cargo test --lib checklist::tests::improvement_upgrade_retires_old_runs_and_requeues_once -- --exact)
(cd desktop && node scripts/build.mjs && npx tsc --noEmit && npx tsx --test --test-name-pattern='^(?:自我改进群卡和详情显示宿主立项、回复斜纹和四组清单，合并与生效按回执推进|问题卡按问题编号打开回退和已回收的原修复，返回后仍能查看两份清单)$' tests/cards.test.ts)
```

## 12 月 31 日　换到 13da607 后启动代理仍未恢复

- 换版后桌面已按新程序重新登记启动代理，launchd 仍以 EX_CONFIG 78 拒绝启动。登记里的签名约束 cdhash 为空，BTM 记下的校验值和新旧两版程序都对不上，重新登记不会刷新它。上面「换版后重新登记一次」的结论不成立，修法要改签名或登记方式，待本人决定。宿主守护进程由换版直接拉起，不受影响。

```sh
launchctl print gui/501/local.e0.guard | grep -E 'last exit code|cdhash' -A2
```

## 12 月 31 日　宿主检查提速

- 每次检查新建 Cargo 主目录，依赖源码路径随之改变，Cargo 把 273 个依赖全部重编。沙箱里 xcrun 读写不了缓存，每调一次编译器或链接器多花约 2 秒。修复任务 T-09896905be6d4755 跑了 91 分钟，约 75 分钟在等检查。
- 现在主目录固定在编译缓存里，编译器、链接器和 SDK 由宿主先查好再交给检查。照宿主环境（3 个并行、xcrun 无缓存）实测同一条用例：原来 599 秒，现在 27 秒；依赖要整个重编时 93 秒。
- 换到 5cd926e 后，自我改进 T-3f6dd2a076484e16 的第一次宿主检查 96 秒（依赖按新主目录重编一次），第二次 26 秒。

```sh
(cd e0d && cargo test --lib checklist::tests::host_runs_one_named_case_with_a_persistent_build_cache -- --exact)
```

## 12 月 31 日　终止也结束失联的任务，并解散空出来的临时群

- 本人终止所有工作后，画布上仍挂着 12 月 30 日的两个临时群。它们各有一个任务当天失联（结果未知，没有清单工作树）。终止原来只停排队、在办、等待和带工作树的失联任务，停下的工作也不解散它的临时群，所以这两个群一直留着。
- 现在终止会停下整棵任务树里的失联任务，原回执照旧保留；群里没有别的在办工作时由宿主安排解散，资源收回后进入解散。

```sh
(cd e0d && cargo test --test groups stopping_work_ends_lost_contact_tasks_and_dissolves_their_temporary_group -- --exact)
```
