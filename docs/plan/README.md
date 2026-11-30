# docs/plan

本目录**只放当前迭代的索引与状态**。v0.11.3 的构建计划、审查报告与 15 份
addendum 已按「是否收口」分流到别处(见下方「文件去哪了」)。

> ⚠ **2026-11-28 归档**：v0.12.1 的三份计划/审计件**任务全部收口**（build-plan 工作项 **33/33 结案**（§11.6b）+ 收口批/发版实测入账（§13.7）；functional-audit 的 rc2 工作清单 **T-01…T-10 全部闭环**（rc4 发布实测入账 · 规范仓 v1.0.4 已发布 · 正式版 `v0.12.1` 已发，`b3bfad6`）；迁移需求清单 **57 条全部处置完毕**（✅39 + 🔧11 + 🔀2 + 📖5））⇒ **三份整份原文 `git mv` 入 [`../history/`](../history/)**（体例同 v0.12.0 批次：**原文保留**，`git log --follow` 追溯；`CHANGELOG.md` / `script/audit_member_threeway.py` / `https_e2e_contract.rs` 的路径引用**同步改指 history**，归档件内部原文不动）。⇒ `docs/plan/` 现在只剩**本文件** + **本轮静态审计报告**（下一行）。
> ⚠ **本轮新产出**：[`wlwl-v0.12.1-static-review-20261128.md`](./wlwl-v0.12.1-static-review-20261128.md) —— 对标 wlwl-spec-v1 **v1.0.4** 的全面静态审计（8 路子领域并行 + 汇总方复读）：**59 条发现（P0 3 · P1 18 · P2 38）**，防误报基线 = 一致性册 §5.4 X-01…X-31 全表核对（31 条收敛代码全部在位）；三批处置建议**待业主裁决**。

> ⚠ **2026-10-27 归档**:`docs/plan/` 现在只剩**本文件** + **v0.12.1 的两份**——
> [`wlwl-v0.12.1-build-plan.md`](../history/wlwl-v0.12.1-build-plan.md)(本轮计划)与
> [`wlwl-迁移需求清单.md`](../history/wlwl-迁移需求清单.md)(**外部提出**，非本仓产出:
> TinyPage 迁移项目 2026-10-27 提交的需求清单,60 条)。
> ⚠ **同日 08:13 的那一版计划已被删除并重做**(commit `198e1ec` → `9bd0f46` 删除 → 本次重写):
> 三处方向变更 = **TLS 改为本轮做(Rust 原生 DLL/SO 动态库扩展)** · **B-3/B-4/B-5 纳入本轮
> (不需要 `ADR-0017` Step 3)** · **原「进路线图」的 4 项全部落地**;裁决分布改为
> **44 条实现侧落地 · 5 条口径答复 · 2 条归应用层**,**无一条以「延后」结案**。
> 同日把 v0.12.0 的三份计划/审计件 + v1.0 对齐审计**整份原文**移入
> [`../history/`](../history/)(`git mv` ⇒ 保留历史,可 `git log --follow` 追溯)。
> ⚠ 这与 v0.11.3 的归档体例**不同**:那批是「合并精简入日次件」,
> 这批是**原文保留**(与 `wlwl-v0.11.3-build-plan.md` 同一体例)。

## 文件去哪了

| 去处 | 放什么 | 为什么 |
|---|---|---|
| [`../history/`](../history/) | **v0.12.1 的三份计划/审计件**（[`wlwl-v0.12.1-build-plan.md`](../history/wlwl-v0.12.1-build-plan.md)、[`wlwl-v0.12.1-functional-audit.md`](../history/wlwl-v0.12.1-functional-audit.md)、[`wlwl-迁移需求清单.md`](../history/wlwl-迁移需求清单.md)） | **2026-11-28 归档**。三份的任务全部收口（33/33 工作项 · 57 条需求全处置 · 正式版 `v0.12.1` 已发）。⚠ **整份原文保留**（不是精简合并），要追溯改动用 `git log --follow` |
| [`../history/`](../history/) | **v0.12.0 的三份计划/审计件**([`wlwl-v0.12.0-build-plan.md`](../history/wlwl-v0.12.0-build-plan.md)、[`wlwl-v0.12.0-rc1-audit-and-fixes.md`](../history/wlwl-v0.12.0-rc1-audit-and-fixes.md)、[`wlwl-v0.12.0-release-audit-20261026.md`](../history/wlwl-v0.12.0-release-audit-20261026.md))＋ **v1.0 对齐审计**([`v1.0-alignment-audit-20261024.md`](../history/v1.0-alignment-audit-20261024.md)) | 2026-10-27 归档。⚠ **整份原文保留**(不是精简合并),要追溯改动用 `git log --follow` |
| [`../history/`](../history/) | **v0.11.3 的正式计划文件**:[`wlwl-v0.11.3-build-plan.md`](../history/wlwl-v0.11.3-build-plan.md)(**偏差台账 §9** + **检查点表 §10**)、[`wlwl-v0.11.3-review-1.md`](../history/wlwl-v0.11.3-review-1.md)、[`wlwl-v0.11.3-review-2.md`](../history/wlwl-v0.11.3-review-2.md)、[`wlwl-v0.11.3-addendum.md`](../history/wlwl-v0.11.3-addendum.md)(追加批次总纲)、[`wlwl-v0.11.3-functional-audit.md`](../history/wlwl-v0.11.3-functional-audit.md)(**第三方功能性审计 + 业主复核 + 11 条落地**,2026-10-20),以及 **14 份已收口的 addendum**(`00`–`11`、`13`、`14`) | 已收口 ⇒ 归档留档。⚠ **整份原文保留**(不是精简合并),要追溯改动用 `git log --follow` |
| [`../active/`](../active/) | **未收口、且仍被引用**的方案:[`addendum-12-sync-primitives.md`](../active/addendum-12-sync-primitives.md)(`std.sync`)、[`x06-x07-unconsumed-token-batch.md`](../active/x06-x07-unconsumed-token-batch.md)(**v1.0 差异登记 X-06 / X-07 / X-16 / X-17 的未消费 `ERR` 令牌批次**,2026-10-23 起)、[`x02-shield-cancel-arrival-time.md`](../active/x02-shield-cancel-arrival-time.md)(**X-02 `SHIELD` 取消推迟口径的机制验证与实施前置**,2026-10-23) | 还没做完 ⇒ 留在「进行中」的位置;**语言规范 §17.0.1 引的就是前者**;后者是 v1.0 规范基线切换后的收敛批次处置册 |
| [`../history/`](../history/) 里的日次件 | 2026-09 起的日次日志 + v0.11 / v0.11.1 / v0.11.2 的归档件(按归档规则**合并精简**) | 老规矩 |
| [`../history/20261022-spec-archive.md`](../history/20261022-spec-archive.md) | **v0.11 规范三册原文**(语言规范 + 标准库规范 + 代理工作说明) | ⚠ **2026-10-22 归档**:`docs/spec/` 与 `docs/stdlib/` 两个文件夹**已从本仓移除** ⇒ 三册原文按册照录于这份**单 md** 归档件(原文保留,不精简合并)。⚠ 同日**再对齐 v1.0**:现行 [`../wlwl-spec-reference.md`](../wlwl-spec-reference.md) 的内容换成 v1.0 ⇒ 这份归档件是 **v0.11 时代的原件** |
| [`../history/20261030-feasibility-probes-archive.md`](../history/20261030-feasibility-probes-archive.md) | **迁移可行性探针 9 份 + README 对照表**（原文照录） | ⚠ **2026-10-30 归档**:`docs/wlwl-feasibility/probes/` **已从本仓移除** ⇒ 9 个 `.wll` 与 README 按原文照录于这份**单 md**（不精简合并）。**归档的理由** ⇒ 那 9 个 `.wll` 与门禁夹具 `impl/tests/probe/cases/P121_probe_*/main.wll` **逐字节相同**（SHA256 实测 9/9），而门禁**只读** `impl/tests/probe/cases/` ⇒ `docs/` 下这份副本**从不被任何测试或 CI 读取**，留着只是两份会漂移的同源文件（**已漂移过**：归档时实测发现 README 的 p07 / p09 / p12 三行与探针实测**相反**，详见归档件「⚠ 归档时发现的漂移」）⇒ **可重跑的证据仍在** `impl/tests/probe/cases/`（门禁 `cargo test --locked -p wlwl-cli --test probe`） |
| **仓根 `.spec1/`**(不入库) | **v1.0 规范的本地工作副本** —— 尚未提升进 [`../wlwl-spec-reference.md`](../wlwl-spec-reference.md) 的内容 | ⚠ **2026-10-22 设立纪律**:**禁止引用该目录里的任何文档**(哪怕内容准确、哪怕有用)。理由是结构性的:它不入库 ⇒ 任何指向它的路径在**别人的 clone 里必然是死链**。**要引用就把有效内容复制进 [`../wlwl-spec-reference.md`](../wlwl-spec-reference.md) 再引用那个**。权威源永远是独立仓 `Laffinty/wlwl-spec-v1`。纪律由机器守卫执行:`impl/crates/wlwl-cli/tests/spec_ref_hygiene_guard.rs`(扫全仓,违规即红) |

⚠ **权威口径脚本的输入目录变了**:方案文件现在分散在 `docs/history/` 与
`docs/active/` 两处 ⇒ [`../../script/phase_strict.py`](../../script/phase_strict.py)
**两处都读**(少读一处会少算 `addendum-12` 的 5 个工作项)。
用法不变:`python script/phase_strict.py` ⇒ **读数不变**(83 项 / 78 完成 /
M5 6/6 · M6 42/42 · M7 23/28 · M8 7/7)。

### 15 份独立方案(业主 2026-10-05 决定「一次性完善标准库」)

总纲:[`../history/wlwl-v0.11.3-addendum.md`](../history/wlwl-v0.11.3-addendum.md) §2 有完整表、
依赖图与裁决点。**`00` 必须最先** —— 它是 L2 三份的硬前置。

| # | 方案 | # | 方案 |
|---|---|---|---|
| 00 | [R0 解释器治本(D11-012)](../history/addendum-00-r0-foundations.md) | 08 | [`std.rand`(先出 ADR)](../history/addendum-08-std-rand.md) |
| 01 | [`std.time` + 假时钟气泡](../history/addendum-01-std-time.md) | 09 | [`std.json` 深度](../history/addendum-09-json-deep.md) |
| 02 | [RE2 式线性正则](../history/addendum-02-regex.md) | 10 | [`std.math` 扩展](../history/addendum-10-numeric-extended.md) |
| 03 | [Unicode 规范化(UCD 一整块)](../history/addendum-03-unicode-normalization.md) | 11 | [`RESULT` 组合子](../history/addendum-11-result-optional-combinators.md) |
| 04 | [KDF / CSPRNG / 常数时间比较](../history/addendum-04-crypto-kdf-secrets.md) | 12 | [**同步原语 `std.sync`**(未收口 → `../active/`)](../active/addendum-12-sync-primitives.md) |
| 05 | [`std.net`](../history/addendum-05-std-net.md) | 13 | [`std.sanitize` 扩展](../history/addendum-13-sanitize-extend.md) |
| 06 | [`std.process` / `std.env` / 路径](../history/addendum-06-std-process-env.md) | 14 | [`std.ai` / `agent` 移出(减法)](../history/addendum-14-ai-agent-demotion.md) |
| 07 | [压缩](../history/addendum-07-compression.md) | | |

## 进行中

| 计划 | 覆盖 | 状态 |
|---|---|---|
| [`wlwl-v0.12.1-static-review-20261128.md`](./wlwl-v0.12.1-static-review-20261128.md) | **v0.12.1 全面静态审计（对标规范仓 v1.0.4，独立仓 `wlwl-spec-v1`）**：8 路子领域并行（词法/求值/错误/并发/OOP/标准库核心/文本安全/系统与扩展）+ 汇总方对全部 P0 与抽样 P1 逐条复读。**59 条发现 = P0 3 + P1 18 + P2 38**（SR-001…SR-059，每条带 `文件:行号` + 规范条款 + 证据 + 修法）：**P0** = ① 闭包调用升级捕获环境全部单元格为可变 ⇒ `SET` 不可变绑定不再报 E0024（违语言册 §3.3 与 X-13 口径）—— ✅ **已修（2026-11-29）**：两处升级点（`invoke_closure` + `run_task_segments`）移除，见 CHANGELOG `[Unreleased]`；② `/`、`%` 的 `i64::MIN ÷ -1` 溢出 panic（exit 101 零诊断）③ `CHANNEL_TRY_SEND/TRY_RECV` 唤醒停泊对端走裸 enqueue ⇒ 被唤醒方永久搁浅（X-24 修过的同款陷阱在 TRY 路径漏改）—— ✅ **②③已修（2026-11-30，双 agent 并行：实现独占 lib.rs + 契约独占两份新测试文件）**，P0 三条全清，见 CHANGELOG `[Unreleased]`。防误报基线 = 一致性册 §5.4 X-01…X-31 全表核对（31 条收敛代码全部在位）+ 在案待办核对；另挖出 **6 条「应登记而未登记」的规范↔实现差异**（UNIQ 平方级、FORMAT 键序分叉、`==` 的 ERR 值形状等）。门禁基线 = 本机全量测试 **3490 passed / 9 failed**（9 条全部环境性：wlwl-error --lib 5 + stdlib_appendix_a_sync 4，两守卫**刻意不回落**、要求规范仓检出，CI 已覆盖）+ fmt 0 diff + clippy 0 error | ✅ **报告已出具**（2026-11-28）⇒ **处置进展**：**P0 三条全清** · **P1 十二条已修**（SR-004/005/007/008/009/010/011/012/017/019/020/021，另顺带 2 条 formatter 同族缺陷 + 1 条新发现的 WHILE-ERR 挂死）· SR-006/SR-018 **需规范侧裁决**（单独立项）· SR-013 **不属实**（审计前提有误，实测合规）· SR-014/015/016 **已修**（取消扫描 / L1 死锁检测 / AWAIT 口径）· 另修 1 条新发现（作用域退出无限等待并吞诊断）。§11 三批处置建议：**批次一** P0 全部 + 低成本 P1（建议本轮修）· **批次二** 6 条未登记差异走一致性册 §5.4 登记 · **批次三** 并发语义/表示层 Rc 化/深度标定单独立项 + 规范侧 H.6 实现注订正 —— **全部待业主裁决后动工** |
| [`../history/wlwl-v0.12.0-release-audit-20261026.md`](../history/wlwl-v0.12.0-release-audit-20261026.md) | **v0.12.0 正式发版前审计（第三份）**：静态 REVIEW（词法/语法 · 标准库成员面 · 错误模型 · 并发）＋ 动态 REVIEW（自写遍历最新特性的 WLWL 范例程序）＋ **技能包 REVIEW**（agent 加载后能否掌握最新特性）＋ 三路交叉确认。对标规范仓 `v1.0.2`（`294dc07`），编译器 `wlwl 0.12.0` | ⚠ **已归档**（2026-10-27）。**22 条事实（P0 4 · P1 9 · P2 9）＋ 4 条规范侧待裁决**。⚠ **P0**：① `check-appendix-a` 在 HEAD **判红**（3 行差异）**且从未接进 CI**（唯一逐字对拍工具失效）；② `std.str::CAT` 的层归属（规范 R2 / 实现 R1）**未登记**；③ 宿主挂起点成员在**模块顶层** `E0014` —— 规范未登记该失败模式；④ **核心内建实参校验诊断的 span 系统性退化为 `<runtime>:0:0`**（29 例抽样 17/17 命中，违 §11.1）。✅ **正面**：17 员齐备、成员面 **231 ≡ 231 ≡ 231**、D-14/D-15/D-16/D-17 行为层全合规、§8.6 丢弃点矩阵 **12/12**、TCP 九员端到端合规、附录 A.2 产生式 **44/50** 完全对齐、**测试套件 102 目标 / 3014 条全绿**。⚠ **测试全绿 ≠ 发版闸门全绿**（P0 里的两条根本不在任何 CI job 里）⇒ 修复批次 **R-1…R-8** 见报告 §4，跨仓待裁决 **S-1…S-7** 见 §5 |
| [`../history/wlwl-v0.12.0-build-plan.md`](../history/wlwl-v0.12.0-build-plan.md) | **v0.12.0（对应规范仓 v1.0.2）**：17 个新公共面成员（D-13）＋ 4 项行为变更（D-14…D-17）＋ §5.4 状态列双向门禁 ＋ 工具链 6 项 ＋ 版本与发布 3 项 ＝ **23 个工作项 / 4 批**（批次 A 公共面 8 · B 行为变更 5 · C 门禁与工具链 7 · D 版本与发布 3），另加批次 E「规则侧联动」5 处。输入 = 交付包 `wlwl-delivery-2026-10-25.zip`（25 条缺口台账）**经独立评审**：采纳 21 条（其中 **6 条需改写**）、待裁决 1 条、不做 3 条 | ⚠ **已归档**（2026-10-27）。**批次 A 进行中** —— 方案已出（2026-10-25）。**规则侧已落两处**（规范仓 commit `1fb23f9` / `fe28070`）：**Q1 裁决**（传输层等待归宿主挂起 + D-18 登记 + D-16 勘误）、**X-25 收敛**（字符串累加器落地 ⇒ §5.4 翻「已实现」）。实现侧：W-01…W-13 **已落地**（含 8 道成员面门禁全绿、`e0103` 28 例全绿、`tcp_contract` 23 例全绿、孤儿双报修正、H.4.3、驱动循环统一）；**W-14…W-23 待开工**。⚠ Q2 / Q5 / Q6 / Q7 / Q8 仍待裁决（均**不阻塞**批次 A） |
| [`../history/wlwl-v0.11.3-build-plan.md`](../history/wlwl-v0.11.3-build-plan.md) | v0.11.3:输出安全 `std.sanitize`(**全员 R2**,性能为契约 —— 树构建净化器 + 全表实体 + 基准存档)+ `std.encode` 哈希 + SQL / 加解密否决成文 + `std.time` ADR-0024 与 regex 调研(只文档) | **M0–M4 全部完成**(M0 `601e76b`、M1 `613f13e`、M2 `875b699`、M3 `d5b47ad` + `2572fba` 收掉 D13-003~010、M4 `200ff9c`);追加批次按**甲路径**推进(见总纲 §4):**M5 6/6 全结项**、**M6 42/42 全结项**、**M7 23/28**(12 `std.sync` 0/5 受阻)、**M8 7/7 全结项**;分支已并入 `main` 并删除(2026-10-20);⚠️ **`tag v0.11.3` 可发** —— 总纲 §4 甲案的「M8 收口」条件**已满足**,且 **CI 全绿**⇒ **由维护者发**。⚠️ **已追加一个批次**(第三方功能性审计 11 条落地,见 [`../history/wlwl-v0.11.3-functional-audit.md`](../history/wlwl-v0.11.3-functional-audit.md))⇒ 该批次所在提交的 **CI 全绿**(run **#267**,4/4 success)⇒ **tag `v0.11.3` 已发**(Release run **#36**)。⚠️ **已归档**(原文含偏差台账 §9 与检查点表 §10) |
| [`../active/addendum-12-sync-primitives.md`](../active/addendum-12-sync-primitives.md) | `std.sync` 同步原语(通道之外的那一半) | ⛔ **受阻** —— 硬前置 `ADR-0017` Step 3(真 state-machine 续跑)未落地;业主 2026-10-08 裁决「一并后放」⇒ **单开一个批次**(登记在「下一迭代」格与台账 `D13-086`)。⚠ 语言规范 §17.0.1 已把「共享可变状态是反模式」写成**与 Step 3 无关**的条款 ⇒ Step 3 落地**不会**自动解锁它。⚠ **2026-10-27 v0.12.1 计划新增**：本轮会落地一个**形态不同**的 `std.sync` —— **原子共享容器**(`COUNTER` / `SHARED_DICT` 等,**不需要**「挂起后越过阻塞点」⇒ 不受 Step 3 阻塞);本文件计划的 `MUTEX` / `CONDITION` / `SEMAPHORE` / `WAIT_GROUP` 那套**仍受阻**,二者不冲突 |

> v0.11.2 已于 2026-10-02 收口(M0–M6 全部完成,复核 N-6 的修复 D12-013 亦已落地),
> 计划与三份审查/复核报告已按归档规则精简入 [`../history/20261002.md`](../history/20261002.md)。
> v0.11.3 立项依据 = 业主 2026-10-02/03 裁决(标准库拓展研究)+ **2026-10-03 追加:
> `std.sanitize` 为旗舰特色功能,性能是硬指标** —— 据此计划重写:`HTML_*` 全族
> 下沉 R2(归层证据沿 ADR-0021 由 W-08 的 R1 原型对照基准留档)、净化器采
> **树构建形态**(tokenizer 方案被 IEEE S&P 2024 mXSS 研究否决)、实体**全表**
> 经生成器落地、幂等性为安全不变量、线性承诺与吞吐目标进 §7.4。
> 命名空间名 `std.sanitize`(`std.html` 被否决,裁决记录见计划附录 A);
> **成员面 99 → 104,命名空间 12 → 13 —— 已达成**(对着生成器锁定的附录 A
> 逐行点过:`std.io` 3 / `std.fs` 3 / `std.json` 2 / `std.format` 1 /
> `std.encode` 8 / `std.text` 2 / `std.sanitize` 3 / `std.collection` 27 /
> `std.str` 7 / `std.math` 32 / `std.test` 6 / `std.ai` 5 / `std.agent` 5)。
> §10 三个开工前裁决点均已闭合:`HMAC_SHA256` 同批落地、W-08 归层对照真做
> (R1 原型在 1 MB 输入上「跑不完」,见 baseline.txt M1 段)、**W-10 缺省净化
> 策略内容**由业主 2026-10-05 指示继续 M4 收口时确认按现状冻结(计划 §10 有记录)。

**历史**:v0.11(已发布)、v0.11.1(已发布)、v0.11.2(已发布,tag `v0.11.2`)。v0.10.x 批次已全部收口;`std.web` 于 2026-10-01 宣告失败并回滚。全部历史归档(语言规范 v0.6–v0.10、
构建计划、偏差登记、审查报告、日次日志)已按归档规则**合并精简**为
`../history/` 下四份汇总;另有一份 **v0.11 规范三册原文**的归档件(整份保留):

| 汇总件 | 覆盖范围 |
|---|---|
| [`../history/20260902-09.md`](../history/20260902-09.md) | 2026-09-02 ~ 09-09 日志 + v0.1 / v0.2 / Phase B 构建计划 |
| [`../history/20260915-22.md`](../history/20260915-22.md) | 2026-09-15 ~ 09-22 日志 + 规范 v0.6–v0.10 / 构建计划 v0.7–v0.10 / 偏差登记 v0.7–v0.10 / 全部版本时代归档件 |
| [`../history/20261001.md`](../history/20261001.md) | **v0.11 批次 A 标准库底座收口** + **v0.11.1 全部产出**(`std.web` 立项、推进与终止) + **v0.11 偏差台账 D11-001 – D11-026 + 终止条 D11-037** |
| [`../history/20261002.md`](../history/20261002.md) | **v0.11.2 构建计划(含偏差台账 D12-001 – D12-013)** + **三份审查/复核报告**(v0.11.0 审查、v0.11.1 复核、v0.11.2 复核) |
| [`../history/20261022-spec-archive.md`](../history/20261022-spec-archive.md) | ⚠ **2026-10-22** —— **v0.11 规范三册原文**(语言规范 + 标准库规范 + 代理工作说明;原在 `docs/spec/` 与 `docs/stdlib/`,两文件夹已移除)。⚠ **整份原文保留**,不精简合并 |

各份的**完整原文在 git 历史**,按 `git log --follow docs/history/<原文件名>` 追溯。

## 当前状态(2026-10-22)

| 项 | 状态 |
|---|---|
| 现行规范 | ⚠ **2026-10-22 变更**:仓内**不再有** `docs/spec/` 与 `docs/stdlib/` 两个文件夹。三册 v0.11 原文合并为**一份**次级规范载体 [`../wlwl-spec-reference.md`](../wlwl-spec-reference.md) ⇒ **同日再对齐到 v1.0**:该文件现在是 **v1.0 规范仓 11 册**(总纲 / 语言核心 / 对象 / 并发 / 一致性 / 标准库六册)合并成的**一份**,由 [`../../script/build_spec_reference.py`](../../script/build_spec_reference.py) 从规范仓重建(重建幂等)。**四段结构**:「语言规范 · N」(§0–§19 + 附录 A/C/E/F/G/H)、「一致性册 · N」(§0–§7,含 §5 差异登记 X-01…X-15)、「标准库规范 · N」(§1–§22 + 附录 A)、「代理工作说明 · N」(本仓自有,不在规范包内)。⚠ **二级标题带册别前缀** ⇒ 仓内 23 处守卫按锚点取章节不撞;**章号与 v0.11 对齐** ⇒ 原有 `§N` 交叉引用仍有效。⚠ **权威处在独立仓** `Laffinty/wlwl-spec-v1`(v1.0),本文件是**次级副本** |
| 现行标准库规范 | 同上 ⇒ 已并入 [`../wlwl-spec-reference.md`](../wlwl-spec-reference.md) 的 `## 标准库规范 · N` 段(⚠ **成员面读数别写死在这里** —— 附录 A 是**冻结快照**、实现面一直在长，两个口径**不是一回事**：附录 A 的表体以 `../wlwl-spec-reference.md` 的「标准库规范 · 附录 A」为准，**当前实现成员面**以 `cargo run --locked --bin wlwl -- namespace` 实测为准〔现 **288 members / 25 namespaces**〕。v0.11 → v1.0 **增删各 0** ⇒ 实现侧零行为变更)。⚠ **附录 A 是 v1.0 的冻结快照**(规范仓注册镜像册 §0.7):本仓生成器保证的是「本仓实现与该快照当前一致」,**不**由镜像跟着实现漂移 —— 差异走一致性册 §5 登记 |
| agent 专用规范 | 同上 ⇒ 已并入 [`../wlwl-spec-reference.md`](../wlwl-spec-reference.md) 的 `## 代理工作说明 · N` 段(与上面两册**冲突时以人读规范为准**;专供 AI agent,可随时改;⚠ v1.0 规范包内**没有**这一册 ⇒ 它是本仓自有内容,不受 v1.0 对齐影响) |
| 最新实现 | **v0.12.0**(v1.0 语义落地第一批:`E0103` 未消费 `ERR` 报告 + `std.io::INPUT` 的 prompt / EOF 口径 + 不可变绑定恢复报 `E0024` + `ai` 包失败码按规范重新归类;规范基线 = 独立仓 `Laffinty/wlwl-spec-v1` 的 `294dc07`（= tag `v1.0.2`）)⇒ ⚠ **tag `v0.12.0` 系先前 agent 私自打出、未经业主同意**(Release run **#37**,2026-10-22 09:01 UTC)—— **不是**有效发布基线,版本线以 **`v0.11.4`** 为准:**版本守卫 job 通过** ⇒ tag 与 `impl/Cargo.toml` 的版本逐字相等(不会发出错版产物);**5 个目标产物全部构建并 cosign keyless 签名**(linux x64/arm64、macOS x64/arm64、windows x64)+ CycloneDX SBOM + spec conformance 门禁 —— 十道 job 全绿。规范仓同步打 `v1.0.1` 标记规范侧发布点(`v1.0.0` 是首个发布点,已发布不移动)。⚠ **本轮(2026-10-23 ~ 24)的 v1.0 对齐收口**:实现侧这条线的版本号 = **v0.11.4** ⇒ **不发 tag**(`impl/Cargo.toml` 的 `[workspace.package] version` **未动**,仍是**已发布**的 `v0.12.0` ⇒ 后经业主 2026-10-24 指令已落 `0.11.4` 并打 tag `v0.11.4` 发布)⇒ ⚠ **`v0.12.0` 未经业主同意,不是有效发布点** |
| 现行实现态 | **M6 八份全部结项(42/42)、M7 五份结项、M8 减法已结项** —— 命名空间 **25** / 成员面 **288**(`wlwl:std.*` 23 + 官方包 `ai` / `agent` 2;`cargo run --locked --bin wlwl -- namespace` 实测,`"surface": "implementation"`)、probe **175**。⚠ **别拿附录 A 的表体当实现读数** —— 附录 A 是 v1.0 冻结快照,当前批次的新增成员**尚待规范仓落表** ⇒ 那是**一致性缺口**不是「额外成员」;两条读数的分工见上一行。⚠ 两条**在案的保留项**,不是遗漏:① **`std.sync` 0/5 受阻**(硬前置 `ADR-0017` Step 3 未落地,业主 2026-10-08 裁决一并后放 ⇒ **单开一个批次**,见「下一迭代」格);② **`tag v0.12.0` 系 agent 私自打出(未经业主同意)**(Release run **#37**)⇒ 版本线以 **`v0.11.4`** 为准—— v1.0 语义批次的四道闸门在发版前全部满足 + CI 全绿;规范仓同步打 `v1.0.1` 标记规范侧发布点(⚠ `v1.0.0` 已发布不移动)。⚠ 另:addendum-14(M8 官方包分发)**已结项**(2026-10-20 订正)—— §4 的机械判据**逐条已满足**,而「部分完成」这个旧措辞的依据(「官方包机制不存在」)已被 2026-10-15 的**实测**证伪;**形态差距 4 条 + 复活条件**已登记(纯形态、**零可观察行为差**),见 `docs/history/addendum-14-ai-agent-demotion.md` §7 W-01。⚠ 本单元格此前是一段 **2617 字符的编年史快照**(停在 2026-10-05 的「M6 已开工 / probe 164」),与同表门禁行的 175 打架 —— **同一页并存两个时间口径**。已改为当前态:进度按 [`wlwl-v0.11.3-build-plan.md`](../history/wlwl-v0.11.3-build-plan.md) §10 检查点表读,分批历史看各 addendum 原文,**详细数字不写在这一格**(写了就会第二次腐烂)|
| 下一迭代 | 未立项。⚠ **v1.0 对齐收口后剩下的待办**(2026-10-24):① ~~**`X-14`**~~ ✅ **已消解**(2026-10-25,**规范侧**消解 —— 总纲 §0.9 的 **D-20**:该形态是语言核心册 §19.1 值语义的内在推论 ⇒ 与 §18.3.1 第 2 条自相矛盾 ⇒ 已**排除**在摊还承诺之外 ⇒ **不再是待办**;实现侧「不排期」的立场不变,可核对锚点仍留在仓内);② ~~**`X-24`**~~ ✅ **已收敛**(2026-10-24,甲案「先放行、再兜底」 —— 强关后真正唤醒 + 排干,再硬清理所有非终态子任务 ⇒ §17.2.3 与 §17.1 同时成立;新契约表 `x24_scope_exit_child_lifetime_contract.rs` 4 例,负向验证 3 条红);③ ~~**V-04 取证**~~ ✅ **已完成**(2026-10-25 收尾批 —— 一致性册 §6.2 的**宿主挂起**那一格由 `scheduling_semantics.rs` 的 **4 条 `h3_10_*`** 取证 ⇒ 期望值手写自并发册 §17.0、负向验证 4/4 必红 ⇒ 规范侧写回「**V-04 清零**」⇒ 四道发布闸门全过 ⇒ 规范侧 `v1.0.2` 已打 tag);④ **作用域结束处 `E0103` 的 span 归位**(报在被调方函数体 ⇒ 会**全局**挪动所有闭包的报告位置 ⇒ 超出单项范围 ⇒ 等业主点头)。其余候选:**`ADR-0017` Step 3(真 state-machine 续跑)** —— **单开一个批次**,开工前须先过「续体保存的数据形态」裁决闸(与批次 B 同一道闸,且批次 B 是它的**前置**);⚠ 实测规模:`runtime.rs` **1726** 行(ADR 估 718 ⇒ **2.4 倍**)、`channel.rs` **482**、`yield_split.rs` **365**,而真正的求值器 `lib.rs` **24 184** 行**不在 ADR 的文件清单里** ⇒ ADR 的 5–7 人周估算覆盖不了真实面(见 `docs/history/wlwl-v0.11.3-build-plan.md` §9 台账 **D13-086**)。其余候选:批次 B `YIELD` 续体保存(**0 细化**,开细化前须先定三件事,见 `../history/20261001.md` §1 —— 其第 2 件与 M5 的 L0 同根「R0 原语补齐」,两份范围尚未对齐)、`std.rand` 的全局状态裁决(需先出 ADR,总纲 G3)、UCD 数据依赖成员合成一块做(需先定 Unicode 版本 G1 与「半张表怎么办」G2)、regex(RE2 式线性模拟,调研见 v0.11.3 计划附录 B)、R1 预编译快照(其价值取决于 M5 完成后 R1 成员还剩多少) |
| 门禁 | `cargo fmt --check` 0 diff;`clippy -D warnings` 0;`cargo test --locked --all-targets` **0 failed**(**测试二进制数随目标增减,不写死** —— 重测:`cargo test --locked --all-targets` 输出里 `test result:` 的行数;⚠ 另有 11 个 bench 目标在 `--all-targets` 下跑在测试模式、不报结果行,两者别混);`cargo deny check` exit 0;`cargo doc --no-deps -D warnings` 0 error(**D11-015 之后已并入本地门禁**;注意 `cargo doc` 不接受 `-D`,须走 `$env:RUSTDOCFLAGS='-D warnings'`);`cargo check --locked -p wlwl-std --features real-ai` exit 0(S-P1-1 之后新增);⚠ **两条仓级纪律守卫**:`impl/crates/wlwl-cli/tests/spec_ref_hygiene_guard.rs`(`.spec1/` 禁引用纪律,扫全仓)+ `impl/crates/wlwl-cli/tests/spec_needle_scope_guard.rs`(规范判据的**作用域**纪律:整册作用域的 needle 一处都不许有,白名单只减不增);probe **175** 用例 —— 175 是 `impl/tests/probe/cases/` 的**用例目录数**(2026-10-15 实测;v0.11.3 M6 新增 `M6_std_encode_kdf_bounds` / `..._argon2id`(KDF 参数越界)、`M6_std_encode_entropy_and_timing`(熵源 + 常数时间)、`M6_std_time_clocks`(`std.time` A1 片)),由单个 `probe_suite` 函数驱动并有 `probe_case_count_matches_inventory` 守卫,**不是** `#[test]` 函数数(`--test probe` 只跑 3 个函数);契约表(2026-10-20 **按各文件 `Case {` 条目重测**)`collection` 127 / `str_math` 156 / `format` 9 / `encode` 83 / `time` 35 / `regex` 43 / `rand` 24 / `fs` 28 / `process` 9 / `compress` 12 / **`net` 38** / **`result` 35** / **`test` 59** / **`text` 64**(原写 20,addendum-03 扩充后未更新)/ **`json` 40**(无 `CASES` 数组,是 40 个独立 `#[test]`;2026-10-20 F-02 后由 38 增至 40)/ **`ai_agent` 18** / **`eval_dict_key` 16** / **`parser_syntax` 11**(无 `CASES` 数组,是 11 个独立 `#[test]`)/ **`spec_example` 2**(无 `CASES` 数组,是 2 个独立 `#[test]`)/ **`temp_scratch` 3**(无 `CASES` 数组,是 3 个独立 `#[test]`;D13-084 新增)/ `sanitize` 107 条(⚠️ `sanitize 107` 是**另一个口径** = 22 转义 + 85 净化/诊断,跨两份文件,`docs/history/addendum-13-sanitize-extend.md` 已标注);条数一律按 **`CASES` 数组里的 `Case` 条目**数,**不是** `#[test]` 函数数 —— `format_contract` 有 **2** 个 `#[test]` 却装 **9** 条用例,当年那行写 `format 39` 就是把两者、又和邻居 `encode 39` 混在一起抄出来的(见 `docs/history/wlwl-v0.11.3-build-plan.md` 的 D13-014);⚠ **重测时记得扣掉每个文件里那一次 `struct Case {` 定义**(否则每个文件恰好多 1);附录 A 是 v1.0 规范仓的**冻结快照**(抄件),`stdlib_appendix_a_sync` 双向锁绿(抄件 vs 规范仓逐字节 + 实现 vs 快照集合相等);附录 G 逐字节不变;基准存档 `benches/baseline.txt` 现有段:M1 / M2 / M3 / **L0** / **L0-A-2** / **L0-A-3a** / **L0-A-3b** / **KDF**(W-05)/ **regex**(W-04)/ **rand**(W-04,段九)/ **result**(W-05,段十)/ **accumulator**(L0-B 守卫,段十一)/ **stats**(W-07,段十二)/ **json**(W-06,段十三)/ **compress**(收尾补,段十四)(路径 `impl/crates/wlwl-eval/benches/`)。⚠ **「共 N 段」这个数没有单一来源,别去数标题** —— 只有 `段九` ~ `段十四` 用 `段N · ` 的标题格式,段一~段八那一批叫的是 `M1` / `M2` / `M3` / `L0` / `L0-A-2` / `L0-A-3a` / `L0-A-3b` / `KDF`(2026-10-15 实测确认) \|。**`std.compress` 的基准段已于 2026-10-15 收尾时补上**(段十四)—— `docs/history/addendum-07-compression.md` 的九处落点表本来没要求它(纯 R2 包装成员,量的是「表示方式」而非算法),但与 02 / 04 / 08 的体例不一致。⚠ 补的过程中发现**第一版写法是坏的**:逐轮深拷贝 `Value` 既主导了读数(占 18%)又是最大噪声源(跨轮摆 **2.3 倍**),改用 `iter_batched` 后降到多数 ±3% —— 推导见 `baseline.txt` 段十四 |
| v1.0 语义批次门禁(本仓 v0.12.0) | 规范仓一致性册 §3.5 的**四道闸门全部满足**:① 总纲 §0.9 的 D 表 **12 项全「已实现」** ② §6.2 的 V-01…V-05 **五项全部有确定性工作量计数证据**(第 8 项失败口径对拍缺口 **0**)③ 公共面 21 个命名空间两侧一致 ④ 跨册引用 0 错。⚠ **新增四份守卫**:`failure_surface_contract`(18 条)/ `complexity_cost_contract`(7 条 —— 其中钉着 §18.3 **规范性上界**的那条 `#[ignore]` 已于 2026-10-23 **去掉**(X-15 收敛)⇒ 现无 `#[ignore]` 残留)/ `scheduling_semantics`(17 条)/ `resource_release_contract`(5 条)⇒ 共 **47** 条,每条都做过**负向验证**(退回缺陷形态必红)。⚠ **未收敛差异只剩 X-14**(业主已定不排期)按 §3.5.1 的「实现待收敛」通道随版存在,已在 CHANGELOG 的「发布说明」一节显式列出并给出收敛路线。⚠ **X-24 已于 2026-10-24 收敛**(甲案「先放行、再兜底」⇒ §17.2.3 与 §17.1 同时成立;新契约表 `x24_scope_exit_child_lifetime_contract.rs` 4 例,负向验证 3 条红)。⚠ **`X-01` 已于 2026-10-23 收敛**(通道关闭**同时**释放停泊的**发送方** ⇒ 它们的 `SEND` 以 `E0054` 失败 —— 并发册 §17.2.3 规定的那个码;新契约表 `x01_channel_close_contract.rs` 6 例,负向验证过)。⚠ **`X-06` 已全步收敛**(集合化 + 逐个报告 + 身份半步因「甲」裁决免做)、**`X-20` 已收敛**(标准库成员的实参边界:那份状态按甲转给该调用的结果)。⚠ **X-07 已于 2026-10-23 收敛**(标准库回调的实参令牌通道打通:`StdHost::arg_tokens()` + `StdHost::call_with_tokens()`,5 个迭代型成员 `MAP`/`FILTER`/`GROUP_BY`/`DEDUP_BY`/`KEY_BY` 先落地;新契约表 12 例,负向验证过)⇒ **同时暴露的三个相邻通道现已全部收口**:内建 `CALL(f,…)` 丢令牌 = **X-16**、语句值丢弃点只认 `Err` 形态的值 = **X-17**、**`*args` rest 形参不带令牌 = X-21**(三条都已向规范仓登记并收敛)。⚠ **本批(2026-10-23 续)又收敛三条**:`X-15`(字典深度相等走哈希索引 ⇒ 键比较 2n,满足 §18.3 的 O(n) 最坏;`complexity_cost_contract` 那条规范性守卫**去掉 `#[ignore]`**)、**X-21**(rest 形参的令牌通道,⚠ breaking)、**X-22**(`TRY` / `OR_DIE` 的 `OK(ERR(..))` 剥壳形态 —— **先在规范册裁决**「取走型取走的是哪一个 `ERR`」,再落实现;⚠ breaking)⇒ ⇒ 当时的未收敛清单只剩 X-02 / X-14 两条(⚠ **终态见本行末尾**)。⚠ **X-02 已于 2026-10-23/24 收敛**(两批:**X-02a** 屏蔽状态 per-task 化 ⇒ 顺带修掉今天就存在的**跨任务遮挡**;**X-02b**「到达时点」判据 ⇒ 三条语义裁决:按目标判定 / 只有作用域退出豁免 / 帧口径 ⇒ ⚠ **可见面变更**)⇒ **X-02 出表** ⇒ ⇒ **未收敛清单 = `X-14`** + **新登记的 `X-24`**(⚠ `X-24`:停泊在通道上的子任务在作用域退出时**不**被终止 ⇒ 违并发册 §17.1 ⇒ 先登记后于 2026-10-24 **已收敛**,见下)⇒ ⚠ **X-23 已于 2026-10-24 消解**(「作用域退出豁免于 `SHIELD`」写进并发册 §17.3 的 SHIELD 语义**第 6 条** ⇒ §3.5.1 的「**缺口要清零**」发布闸门清零)⇒ ⚠ 规范侧已打 `v1.0.1` 标记规范侧发布点(`v1.0.0` 已发布,不移动) |
| 已立项范围 | v0.11:**批次 A 标准库底座**(ADR-0021/0022/0023)**已收口**;批次 B `YIELD` 续体保存**已立项但未细化**;v0.11.1:`std.web` **已终止并回滚**;v0.11.2:**已收口**(M0–M6 + 复核 N-6 修复 D12-013),**已发布**;v0.11.3:**已收口,已发布**(tag `v0.11.3`,输出安全 + 哈希 + 第三方功能性审计 11 条落地;SQL / 加解密否决成文,time / regex 只出文档);v0.12.0(⚠ 未经业主同意的 tag):**v1.0 语义落地第一批**(规范在独立仓 `wlwl-spec-v1`,基线 `46b153b`;`E0103` 批次 + X-05/X-09 收敛 + X-04 字典哈希索引 + X-12 别名形态收敛 + V-01/V-02/V-04/V-05 取证守卫)⇒ **已收口,已发 tag**(`v0.12.0`) |


> **v1.0 对齐审计报告(2026-10-24)**：见 [`../history/v1.0-alignment-audit-20261024.md`](../history/v1.0-alignment-audit-20261024.md)
> —— 静态门禁 + 动态探针 + skill 示例交叉验证；结论「核心语义对齐，无发版阻断」；
> 新发现 F1(E0103 span 在绑定+裸实参下退化为 1:1)，整改建议见该文 §5。

> **v0.12.0 构建方案(2026-10-25)**：见 [`../history/wlwl-v0.12.0-build-plan.md`](../history/wlwl-v0.12.0-build-plan.md)
> —— 对应规范仓 **v1.0.2**（`294dc07`，**已推送且已打 tag** `v1.0.2`）。⚠ **输入不是规范而是一份交付包**
> （`wlwl-delivery-2026-10-25.zip`，25 条缺口台账 + 参考实现），本方案对它做了**独立评审**：
> 补丁 `git apply --check` 通过、参考实现**编译通过**、失败面**有界**（8 个测试目标，
> 全部是「成员面计数 / 抄件忠实度」类，**不是行为回归**）⇒ **可作底座，但不可照抄**：
> **6 处「照抄即不合规」**（含 3 处交付包自己漏做的：切段任务体的 `E0103`、
> `TO_INT` 的 3 种接受形态、`TCP_SET_TIMEOUT` 的语义空转）。
> ⚠ **交付包当年「8 个目标预期红」的状态已作废** —— 规范 v1.0.2 已把 17 个成员写进
> 附录 A（冻结快照）⇒ 本轮的验收标准是**这些门禁转绿**。
> ⚠ **5 个待裁决点**在 §7，其中 **Q1 / Q3 / Q4 硬阻塞**。

## 挂账项

| 编号 | 内容 |
|---|---|
| D11-004 | ~~`SORT` 的自定义比较器返回 `ERR` 时返回值被拆成载荷~~ **已了结(v0.11.1,实测证实)** —— 复核报告 §1.3 判为已修,本轮实测 `SORT([2,1],cmp)` → `IS_ERR=TRUE` / `TYPE=RESULT` / `ERR_PAYLOAD="cmp-boom"`。此前此处长期挂着,根因与三条修法见 `../history/20261001.md` |
| D11-022 | `StdCtx::warnings` 是无人排空的死汇,`W0052` 永不浮现。**凡依赖「推一条警告就能被看到」的设计都不成立** —— 走警告通道等于静默丢弃 |
| D12-001 – D12-013 | v0.11.2 偏差登记(含 2 条**已知限制**:`NFC`/`NFD` 判不等(D12-004)、`CHUNK`/`WINDOW` 的平方级上限(D12-009);D12-013 为复核 N-6 的 `MIN_BY`/`MAX_BY` 空数组缺陷,**已修复**)。逐条状态与证据见 [`../history/20261002.md`](../history/20261002.md) §1 |


## 历史归档去哪找

| 要找什么 | 去哪 |
|---|---|
| 2026-09-02 ~ 09-09 日志 + v0.1 / v0.2 / Phase B 构建计划精简 | [`../history/20260902-09.md`](../history/20260902-09.md) |
| 2026-09-15 ~ 09-22 日志 + 规范 v0.6–v0.10 / 构建计划 v0.7–v0.10 / 偏差登记 v0.7–v0.10 / 全部版本时代归档件精简 | [`../history/20260915-22.md`](../history/20260915-22.md) |
| v0.11 / v0.11.1 全部产出(含 `std.web` 的失败记录与复活前置条件)+ 偏差台账 | [`../history/20261001.md`](../history/20261001.md) |
| v0.11.2 构建计划(含 D12 台账)+ 三份审查/复核报告 | [`../history/20261002.md`](../history/20261002.md) |
| **v0.11.3 的计划与 15 份 addendum 原文** | [`../history/`](../history/)(整份保留,`git log --follow` 追溯) |
| **v0.11 规范三册原文**(语言规范 + 标准库规范 + 代理工作说明;2026-10-22 从 `docs/spec/` 与 `docs/stdlib/` 移出) | [`../history/20261022-spec-archive.md`](../history/20261022-spec-archive.md)(整份保留) |
| 任一归档件的**完整原文** | git 历史(`git log --follow docs/history/<原文件名>`) |
