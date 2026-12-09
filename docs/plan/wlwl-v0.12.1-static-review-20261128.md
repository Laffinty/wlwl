# wlwl v0.12.1 全面静态审计报告（对标 wlwl-spec-v1 v1.0.4）

| | |
|---|---|
| **审计对象** | 实现仓 `Laffinty/wlwl`，HEAD = `b3bfad6`（v0.12.1 正式版发布结果入账；工作树干净） |
| **对照标准** | [`Laffinty/wlwl-spec-v1`](https://github.com/Laffinty/wlwl-spec-v1) **v1.0.4**（11 册）；审计基准读本仓次级规范载体 [`../wlwl-spec-reference.md`](../wlwl-spec-reference.md)（来源基线 v1.0.4） |
| **审计日期** | 2026-11-28 |
| **审计方式** | **纯静态**（逐行读码 + 规范条款逐条对拍；实现仓源码约 11.7 万行 / 12 crates）。8 路子领域并行审计 + 汇总方对全部 P0 与抽样 P1 **逐条复读核实** |
| **发现总计** | **59 条**：**P0 × 3** · **P1 × 18** · **P2 × 38**（编号 SR-001…SR-059） |
| **审计者结论** | v0.12.1 的公共面、错误码表、附录 A/G 三方对拍、全部已登记差异（X-01…X-31）与 v0.12.1 三大件（TLS 扩展 / B-2 唤醒一个 / B-6 兜底臂）**均实测合规**；但求值器核心存在 **3 条 P0 级语义/健壮性缺陷**（均已由汇总方复读确认），其中 1 条直接破坏 §3 的 E0024 语义。建议按 §11 的三批处置推进 |

---

## 0 本文档的契约

- **是**：一份**可证伪**的静态审计 —— 每条发现带 `文件:行号`、规范条款、代码证据与建议修法。
- **是**：下一轮（v0.12.2 或补丁轮次）的**工作输入** —— §11 给出三批处置切分。
- **不是**：动态验证报告 —— 除 3 条 P0 由汇总方做代码级复读确认外，各发现未在运行时复现（本机 cargo 门禁读数见 §3）。
- **不是**：对已登记差异的重审 —— 一致性册 §5.4 的 **X-01…X-31**（全部「已实现」）、在案待办（E0103 span ④ 等）、计划登记的降级（⑬⑭⑮ 等）**均按「与登记读数一致即不是缺陷」处理**；只有**与登记读数不一致**或**应登记而未登记**的才入清单（见 §10）。

### 0.1 状态标记

| 标记 | 含义 |
|---|---|
| **确认** | 代码路径无歧义，静态推演可完全确定行为 |
| **确认（已复读）** | 汇总方逐行复读过代码，与子审计结论一致 |
| **疑似** | 静态推导完整但缺运行时复现，或条款解读存在歧义（文中写明缺什么） |

---

## 1 一句话结论

> **规范符合性的「骨架」是好的**：公共面 288 员/25 命名空间三方一致、错误码表零新增零缺失、X-01…X-31 全部收敛落地、§8.6 丢弃点矩阵 8 格齐备、§17 结构化并发六项重点修复（X-01/X-02/X-23/X-24/B-1/B-2）全部有代码与契约。**但本轮新挖出 3 条 P0**：① 闭包调用把捕获环境的全部单元格升级为可变 ⇒ `SET` 不可变绑定**不再报 E0024**（直接违语言册 §3.3 与 X-13 的登记口径）；② `i64::MIN / -1` 与 `%` 触发 Rust 整数溢出 panic（exit 101、无诊断，违 §11 的「失败可见」纪律）；③ `CHANNEL_TRY_SEND/TRY_RECV` 唤醒停泊对端走裸 `enqueue`，被唤醒方**永久搁浅**（X-24 修过的同款陷阱在 TRY 路径漏改）。另有 18 条 P1（语义偏差、漏报错报、扩展机制边界）与 38 条 P2（健壮性/性能/文档漂移）。

---

## 2 方法与覆盖面

### 2.1 八路子领域审计

| 路 | 领域 | 覆盖代码 | 对拍规范章节 | 发现 |
|---|---|---|---|---|
| A1 | 词法/语法/AST/Formatter | wlwl-lexer、wlwl-parser、wlwl-ast、wlwl-formatter（约 7.9K 行） | 语言册 §1、§12、§11、附录 A | 11 条（4 P1 / 7 P2） |
| A2 | 求值器核心语义 | wlwl-eval/lib.rs（28.1K 行）、wlwl-value、registry.rs、stdlib_mirror.rs | §2–§7、§18、§19、附录 G、附录 H | 13 条（2 P0 / 5 P1 / 6 P2） |
| A3 | 错误模型与诊断 | wlwl-error、eval 错误模型部分、diag_output.rs | §8、§11 | 5 条（1 P1 / 4 P2） |
| A4 | 并发运行时 | runtime.rs、channel.rs、task.rs、yield_split.rs、eval 并发部分 | §17、§16、§19、附录 H | 9 条（1 P0 / 3 P1 / 5 P2） |
| A5 | OOP/行为类型/模块/类型检查 | wlwl-types、eval/parser OOP 部分、protocol.rs | §9、§13–§16、附录 E、附录 G | 5 条（5 P2） |
| A6 | 标准库核心面 | io/fs/json/format/collection/stats/math_ext/test_native/kernels + wlwl-toml + R1 门面 wl/std/*.wll | 标准库册 §1–§8 | 6 条（2 P1 / 4 P2） |
| A7 | 标准库文本/安全面 | text/sanitize 全族/regex/encode/unicode/result | 标准库册 §11–§13、§16、§22 | 3 条（1 P1 / 2 P2） |
| A8 | 系统面/扩展/CLI | time/rand/env/process/compress/net/tcp/log/sync/signal/ai/agent + wlwl-ext + wlwl-cli + ext/wlwl-tls-ext | 标准库册 §9–§10、§15、§17–§21、§23–§26 | 7 条（2 P1 / 5 P2） |

### 2.2 汇总方复读核实的条目

- **全部 3 条 P0**（SR-001 / SR-002 / SR-003）—— 逐行复读，结论「确认（已复读）」。
- 抽样 P1：SR-008（Cell 快路径）、SR-011（控制流丢令牌的静态路径）、SR-018（UNIQ 平方级）、SR-020（FFI 截断）—— 复读一致。

### 2.3 证据边界（防过度解读）

- ❌ 未在运行时复现任何一条（静态推演为主）；标注「疑似」的条目需要一条判别性用例定案。
- ❌ 本机门禁只覆盖 Windows 平台；`#[cfg(unix)]` 段的合规性依据 CI（run #341 起三平台全绿）+ 本轮静态读码。
- ✅ 防误报三件套先读后审：一致性册 §5.4 全表、代理工作说明 §5、docs/adr/ 0008–0035。

---

## 3 门禁基线（本机实测，2026-11-28）

| 门禁 | 读数 | 说明 |
|---|---|---|
| `cargo test --locked --all-targets --no-fail-fast` | **137 个 result / 135 个 target 0 failed；3490 passed / 9 failed** | **9 failed 全部是环境性、集中在 2 个 target**：`wlwl-error --lib`（5）与 `stdlib_appendix_a_sync`（4）的守卫**刻意不回落**仓内抄件，要求规范仓检出在同级目录或 `WLWL_SPEC_PATH` / `WLWL_SPEC_V1_DIR`（本机未检出 `wlwl-spec-v1`）⇒ CI 由 spec checkout 步骤提供 ⇒ **非实现缺陷**（两处 panic 文本自己写明这一设计，与 ci.yml 现状一致） |
| `cargo fmt --all -- --check` | **0 diff** | 本机实测 |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | **0 error** | 本机实测（与 ci.yml 逐字同命令） |
| `cargo deny` / `cargo doc -D warnings` | 本轮未重跑 | 最近权威读数 = CI run #341 三平台全绿（见 [`../history/wlwl-v0.12.1-functional-audit.md`](../history/wlwl-v0.12.1-functional-audit.md) §证据） |
| 规范侧 | 镜像 v1.0.4、重建幂等、附录 A/G 三方对拍绿 | 沿用收口批实测（run #341 + `audit_member_threeway.py`） |

> ⚠ **注意**：本机测试跑动时的读数基于**本机重新物化的 Cargo.lock**（主仓 lock 不入库 ⇒ 依赖解析随当天 crates.io 漂移，这正是 functional-audit T-09 已登记的「主 workspace 依赖集未冻结」残留项）。

---

## 4 P0（3 条）

### SR-001【P0】闭包每次调用把捕获环境的全部单元格升级为可变 —— `SET` 不可变绑定不再报 E0024

- **位置**：`impl/crates/wlwl-eval/src/lib.rs:12535-12540`（`invoke_closure` 升级循环）；捕获源 `lib.rs:9657`（`env: self.env.clone()`，共享同一批 cell `Rc`）
- **条款**：语言册 §3.3（可变标志「一经设定不再改变」、闭包按**原标志**判定可写）、§3.4（E0024）；一致性册 **X-13** 登记读数「可变性建绑定时定、**永不变**」
- **证据**：
  ```rust
  // [v0.4 spec Sec. 6.4 / 附录 E.4.6 E-CloCap] Upgrade every cell
  // in the captured environment to MUTABLE.
  for scope in &captured_scopes {
      for cell in scope.values() {
          cell.borrow_mut().mutable = true;
      }
  }
  ```
  值层自己的注释明写该规则**已废除**：`wlwl-value/src/lib.rs:1846-1850`「there is no closure-capture upgrade (**removed from v0.6**; the v0.4/v0.5 "first closure call upgrades cell" rule was deemed too magical and removed)」。E0024 的判据就是 cell 的 `mutable` 标志（`lib.rs:12173` 起的 SET 路径）⇒ 调用**任意**函数后，调用方词法作用域里**全部**不可变绑定变可写。
- **后果**：`LET(x, 1); LET(f, FUN((), x)); f(); SET(x, 2);` 规范必须报 E0024，实现**成功改写**。顶层每个函数调用都会把全局不可变绑定集体升格 —— §3 的不可变性、X-13 的登记口径、`e0024` 契约（只测「不经过函数调用」的形态）全部被架空。
- **建议修法**：删除该升级循环（§3.3 语义下 `SET` 依赖单元格原标志即可）；补契约「闭包调用后 `SET` 不可变捕获绑定 ⇒ E0024」（现有测试全都不覆盖「调用函数后再 SET」这一形态，所以今天全绿）。
- **置信度**：**确认（已复读）**。
- **✅ 已修（2026-11-29，处置批一）**：核实发现升级点共**两处**（比本报告初记多一处——`run_task_segments` 首跑分支自带同款升级，被 v0.7 时代 C7 用例钉住）；两处均已移除，§3.3 语义恢复。动态复现 4/4 符合预期（两个原缺陷形态改报 `E0024`、两个对照不变）；新契约 `closure_mutability_contract` 6 例；负向验证（恢复缺陷形态）恰好 3 例红。波及面 = 15 个升级依赖的内嵌 fixture 改 `LET MUT`/翻转 + 1 个示例（`phase2_demo.wll`）+ 1 条并发契约 fixture（`x24_d`），R1 标准库/probe/skill 零改动。详见 `CHANGELOG.md` 的 `[Unreleased]` 节。

### SR-002【P0】`/` 与 `%` 的 `i64::MIN ÷ -1` 整数溢出 panic（exit 101、零诊断）

- **位置**：`impl/crates/wlwl-eval/src/lib.rs:7226`（`builtin_div`）、`lib.rs:7267`（`builtin_mod`）
- **条款**：语言册 §2.2（溢出失败必须可见，同族走 E0035）；§11 的失败可见纪律；同文件 `builtin_substr`（:3166-3178）已为同族问题写过专项修复说明
- **证据**：两处只挡除零（`if *i2 == 0 { E1003 }`），随后直接 `i1 / i2` / `i1 % i2`。Rust 的 `i64::MIN / -1` 与 `i64::MIN % -1` 是**整数溢出 panic**（debug/release 均崩），`catch_unwind` 之外的进程级后果 = exit 101 + 裸 panic 文本。同族 `+` / `-` / `*` / `NEG` 都有 checked 判定报 E0035，唯 `/`、`%` 缺。
- **后果**：`/(INT(-9223372036854775808.0), -1)` 一类**合法程序**使解释器裸崩，无诊断、无错误码归属。
- **建议修法**：两处各加一行 `if *i1 == i64::MIN && *i2 == -1 { return Err(E0035 …); }`（消息与 `+/-/*` 同族）；补一条契约用例。
- **置信度**：**确认（已复读）**。
- **✅ 已修（2026-11-30，处置批一）**：两处守卫落地，消息与 `+`/`-`/`*` 族逐字同款；新契约 `arithmetic_overflow_contract` 9 例（tests/ 此前 `/`/`%` 无溢出测试、`+` 亦无溢出契约）；负向验证（`git archive 6017344` 独立构建）恰好溢出两例红。

### SR-003【P0】`CHANNEL_TRY_SEND` / `CHANNEL_TRY_RECV` 唤醒停泊对端走裸 `enqueue` —— 被唤醒方永久搁浅

- **位置**：`impl/crates/wlwl-eval/src/lib.rs:6353-6356`（TRY_SEND 成功臂）、`:6388-6391`（TRY_RECV 成功臂）→ `channel_reenqueue_woken`（:6004-6011，只 `enqueue`）；对照组：SEND/RECV 走 `wake_channel_op_waiter`（:6068-6070 / :6221-6239，会转任务状态）
- **条款**：并发册 §17.2.1（配对成功的双方都被标记为**就绪**）、附录 H.3.5/H.3.6（恢复半 `τ.state := pending`）
- **证据**：`pop_receiver_waiter()` 已把对端**摘出等待名单**，随后只 `enqueue(tid)` 不转状态；而 `runtime.rs:692-699` 的 `begin_run` 对 `Suspended` 直接返回 `None` ⇒ 该任务被弹出运行队列后被跳过 —— **既不在等待名单、也不在就绪态、再无任何唤醒路径可达**。X-24 的修法注释自己就写着这个陷阱（「此前只 enqueue ⇒ 任务仍 Suspended ⇒ begin_run 拒绝运行」），SEND/RECV/CLOSE 三条路径都改了，**TRY 两条漏改**。
- **后果**：停泊接收方/发送方被 TRY 操作唤醒后**永久搁浅**：其后续副作用永不发生；同步通道的值滞留 buf（`CHANNEL_LEN` 可观察）；若被 `AWAIT` 得 `E0053`，否则在作用域退出时被静默硬取消。现有 TRY 契约测试均无「停泊对端并存」形态，测不到。
- **建议修法**：两处 `channel_reenqueue_woken(ev, woken)` 改为逐个 `ev.scheduler.wake_channel_op_waiter(tid)`（一行×2）；补一条「TRY_SEND 唤醒停泊接收方」契约。
- **置信度**：**确认（已复读）**。
- **✅ 已修（2026-11-30，处置批一）**：两臂改走 `Scheduler::wake_channel_op_waiter`（与 SEND/RECV 同款）；`channel_reenqueue_woken` 成死代码已删。⚠ 修复批顺带成文的可测面事实：TRY_SEND 不走 `try_pair_send` ⇒ 同步通道有停泊接收者时恒 `FALSE` ⇒ 可触达面 =「缓冲通道 + 停泊对端」组合；且通道唤醒按**段首整体重跑** ⇒ 对端任务体只许含目标通道操作（契约头注释成文）。新契约 `channel_try_wakeup_contract` 5 例；负向验证恰好 ①② 红（`got E0053`）。

---

## 5 P1（18 条）

> 格式：编号｜标题 —— 位置；条款；要点；修法；置信度。详版证据在各路子审计原始记录中均有，此处保留可直接定位的最小证据。

### 词法 / 语法 / Formatter（A1）

**SR-004**｜Formatter 对「插值体含多语句块」产出空 `${}`：表达式静默丢失 + 幂等被破 —— `impl/crates/wlwl-formatter/src/lib.rs:341`（`render_inline(e).unwrap_or_default()`，根因 :85-93）。`${(A(1); 2)}` 是合法程序（§1.8 插值体按完整表达式语法），多语句块无 inline 形态 ⇒ 写出**空** `${}` ⇒ 再解析为 `Interpolated([])`（同时击穿 ast/lib.rs:56-57 的「at least one part」不变量）⇒ 二次 fmt 得 `""` ⇒ 一次 fmt 输出与二次不相等（幂等破坏），且被丢弃的是**带副作用的表达式**。formatter 的 100+ fixtures **无一条插值用例** ⇒ 测不到。修法：`StrPart::Expr` 分支改用 `render(e, 0)`；`unwrap_or_default` 换显式报错；补插值 fixtures。**确认**。
  - ✅ **已修 2026-11-30**：新增 `Slot` 三态 + 拆掉全部 5 处 `unwrap_or_default()`；顺带修同族两缺陷（表达式位块丢括号、`quote()` 不转义 `$`）。契约 formatter 41 例（28 形态扫描）。

**SR-005**｜字符串/字节串字面量接受裸 CR（LF 报 E0002、CR 静默收进值）—— `impl/crates/wlwl-lexer/src/lib.rs:838-845`（read_string 兜底臂）、`:575-590`（read_bytes 同款）。§1.8 的 `string_element` 排除换行，而 §1.1 明文 `\r` 是三种等价换行之一 ⇒ `"a<CR>b"` 应与 `"a<LF>b"` 同报 E0002，实测路径 rc=0、值内含 0x0D。D11-026 的换行测试只覆盖 token 间与块注释内，字符串内部未覆盖。修法：两处兜底分支把 `b'\r'` 与 `b'\n'` 同判 E0002；补一条判别性测试。**确认**。
  - ✅ **已修 2026-11-30**：`read_string`/`read_bytes` 兜底把裸 CR 与 LF 同判 E0002。契约 `lexer_crlf_and_span_contract` 17 例。

**SR-006**｜解析/词法/格式化全链路无递归深度上限，深层嵌套栈溢出且不可诊断 —— `impl/crates/wlwl-parser/src/lib.rs:770/2688/679`、`wlwl-lexer/src/lib.rs:1228/1263/878`、`wlwl-formatter/src/lib.rs:453`、`wlwl-ast/src/stable.rs:82`。四条递归路径均无深度计数；CLI 用 512MB 线程缓解，但**库 API（`wlwl_parser::parse` 公开面）只有默认 8MB 栈**；栈溢出不是 panic，`catch_unwind` 接不住 ⇒ 无任何诊断、退出码不在规范表内。eval 侧同类问题已按 `MAX_CALL_DEPTH=2000`「标定 + 保守取值」收敛，本侧未做同款。修法：按 eval 侧同款流程给四条递归路径加标定上限（超限报既有解析码）。**确认**（无上限）；崩溃阈值未实测。

**SR-007**｜插值体内所有 AST 节点 span 指向内层假坐标（1:1 起），用户可见诊断错位 —— `impl/crates/wlwl-lexer/src/lib.rs:915-933`（内层 `lex` 以插值体为坐标系，无重映射）、`wlwl-parser/src/lib.rs:2496-2527`。第 10 行的 `"${nope}"` 里未定义名 E0020 会报「line 1」。违 §11.1 的位置字段语义。修法：`read_interp_body` 记录内层体在源文件的起始 (line,col)，对内层 token span 做一次性平移。**确认**。
  - ✅ **已修 2026-11-30**：`read_interp_body` 对内层 token span 做基址平移；实测 `${未定义名}` 从报 `1:1` 改为报 `10:10`。

### 求值器核心（A2）

**SR-008**｜累加器快路径放宽 `+`/`CONCAT` 的操作数类型：识别命中时标量右操作数被静默追加，未命中报 E0030 —— `impl/crates/wlwl-eval/src/lib.rs:7102-7108`（`+` 的 Cell 分支）、`:2904-2916`（CONCAT 同款）。`LET MUT(acc, []); WHILE(<(LEN(acc),3), SET(acc, +(acc, 5)));` 被识别 ⇒ 输出 `[5,5,5]`；同一形状只要多一处 `acc` 普通读（判 miss）即报 `E0030: cannot add ARRAY and INTEGER`。违 §4.3 的 `+` 类型规则与 ADR-0032 S4 自己的验收判据「识别成功时输出与不识别时逐字节相同」。修法：Cell 分支右操作数非 `Array`/`Cell` 走原类型错分支。**确认（已复读）**。
  - ✅ **已修 2026-11-30**：Cell 分支对非 Array 右操作数落到既有类型错分支（不再静默 push）。

**SR-009**｜`acc_cell_share` 不检查被调者是否被用户遮蔽 —— `lib.rs:10429-10447`（对照字典版 `acc_dict_share:10487` 有 `self.env.get(callee).is_some()` 防护，数组版缺）。`allow_builtin_shadow` 下用户函数拿到共享可变 cell ⇒ 循环中途无 `SET` 的旁路观察值随原地追加变化（违 §19.1 值语义）。触发面窄（需特性开关）。修法：照抄字典版的遮蔽检查。**确认**。
  - ✅ **已修 2026-11-30（降 P2）**：补遮蔽检查 + `builtin_len` 补 `Value::Cell` 臂；⚠ 核实确认原报「漂移后果」不成立（`CellVec::clone` 深拷贝）。

**SR-010**｜strict_types 边界检查没有 INTEGER→FLOAT 放宽 —— `lib.rs:12484-12520`（纯字符串等值比较）。违 §5.2.1（「INTEGER 满足 FLOAT……静态层的判定必须一致」）与 ADR-0010 的明确决定（silent upcast even under strict）；ADR 记载的落点 `strict_types_invocation_check` 在现源码已不存在。`FUN((x: FLOAT), x)` 传 `1` 在 strict 下报 E0033。修法：比较前加数值放宽；补契约。**确认**。
  - ✅ **已修 2026-11-30**：strict_types 加 `INTEGER` 满足 `FLOAT` 放宽（反方向不放宽）。

**SR-011**｜控制流构造把 Transfer 转移出来的未消费令牌静默丢弃 ⇒ E0103 漏报（4 处同族）—— `lib.rs:9933-9954`（IF 无 else）、`:10194-10199`（WHILE 条件）、`:13285`（MATCH default 臂）、`:10239`（FOR 迭代源）。条件/scrutinee/迭代源按 Transfer 读走令牌后，命中臂结果（`eval_expr(then_branch)` 等）不并回集合 ⇒ `LET(a, [ERR("x")]); IF(a, 0);` 一条 E0103 都不报。X-17 的登记读数只覆盖语句值丢弃点，控制流这一族不在登记内。修法：四处收尾把源 Outcome 的 `unconsumed` 并集挂到结果（同 `eval_match` 命中臂的 `distribute_unconsumed` 机制）。**确认（静态路径已复读）；运行时复现待补**。
  - ✅ **已修 2026-11-30**：实测 **7 处**（比本报告多 3 处）令牌丢点全部并回结果；连带订正 `result_contract` 一条过期期望（E0102 ⇒ E0103，依 X-20）。

**SR-012**｜MATCH / LET 的字面量模式用同型相等，不满足 §7.2「按 §2.4 相等匹配」—— `lib.rs:13218-13227`（`values_equal_loose` 落兜底 `false`）。§2.4 规定 `==(1, 1.0)` 为 TRUE ⇒ `MATCH(1.0, [[1, "int"]])` 按规范应命中，实现落 default。修法：字面量模式改走 `values_equal`（容器型字面量模式不存在，无副作用面）。**确认**。
  - ✅ **已修 2026-11-30**：`values_equal_loose` 加跨型数值臂 + 静态侧 `matchx.rs` 的 `LitKey` 归一。

### 错误模型（A3）

**SR-013**｜`==` / `!=` 对 `ERR` 操作数返回布尔而非透传该 ERR（令牌半边对、值形状半边缺）—— `lib.rs:7280-7288`（`builtin_eq`/`builtin_ne` 直接 `values_equal` 返回 Boolean）。语言册 §2.4 明文「任一操作数为 `ERR` 变体时，比较函数**不求布尔**，而是透明传播该 `ERR`」；§8.3 同。实现把 `==` 放进消费者注册表跳过透明短路，只落了令牌转移（`e0103_contract` 的 s861 用例只钉令牌）⇒ `TYPE(==(ERR("x"),1))` = `"BOOLEAN"`、`==(ERR("x"),ERR("x"))` = `TRUE`，规范要求两者都是那个 ERR 本身。`:6792` 的注释自己引用了 §2.4 —— 属「读到了、只做了一半」。修法：两内建入口先判 `Value::Err` 操作数，命中即透传；补值形状契约。**确认**。
  - ❌ **核实结论：不属实（2026-11-30）** —— 本条的前提「`==` 在消费者注册表里」与实现**不符**：注册表（`lib.rs` 的 `ERR_CONSUMER_REGISTRY`）**不含** `==`/`!=` ⇒ 它们走 `eval_call` 的通用 ERR 短路 ⇒ `builtin_eq` 在 ERR 实参下**不可达**。实测：`TYPE(==(ERR("x"),1))` = **`RESULT`**（不是 BOOLEAN）、末条形按 §8.5 报 **E0102 逃逸** ⇒ 符合 §2.4（镜像 472）「不求布尔，而是透明传播」。⚠ 仅余**注释矛盾**（:6729 说「不在注册表」、:6790 说「在注册表里」）⇒ 已随本批订正注释。**实现不需要改**。

### 并发（A4）

**SR-014**｜§17.8「每轮调度前取消扫描」缺失：挂起中被 `TASK_CANCEL` 的任务不生效 —— `impl/crates/wlwl-eval/src/runtime.rs:743-750`（`dispatch_cancellations` 只清 run_queue）、`lib.rs:11119-11136`（取消检查仅覆盖进入运行的任务）。对 Suspended 目标只置 `cancel_requested`、不入队 ⇒ 标志永不被观察；`AWAIT` 驱动循环空转后报 `E0053` 而非规范要的 `ERR(kind="Cancelled", task, reason)`。修法：调度空转点扫描「`cancel_requested && Suspended(通道停泊)`」的任务 ⇒ 转 Cancelled + 清等待登记 + `wake_dependents`。**确认**。
  - ✅ **已修（2026-11-30）**：新增 `Scheduler::scan_pending_cancellations()`（`runtime.rs`）——真扫描「已置 `cancel_requested` 且未终态」的停泊任务：清通道等待登记 + 置 Cancelled + `wake_dependents`；接线到每轮调度前（AWAIT 驱动循环 + 排干循环）⇒ 父 `AWAIT` 改得 `ERR(kind="Cancelled")`（复用 `builtin_await` 既有的 `Awaited::Cancelled` 臂）。⚠ 不动 `AwaitingChild` 停泊（X-02a/X-02b）与 SHIELD 推迟（X-02）。

**SR-015**｜无人 `AWAIT` 的同作用域通道死锁不报 E0065 —— `lib.rs:11874-11933`（L1 检测唯一调用点在 AWAIT 驱动循环内）。§17.7 严格态要求死锁抛 E0065 并终止（exit 1）；若死锁兄弟无人 AWAIT，`pop_scope` 排干后直接硬取消 ⇒ 程序 exit 0，E0065 不可达。修法：`scheduler_run_until_idle` 空转退出前对每个含停泊任务的作用域跑一次 L1。**确认**。
  - ✅ **已修（2026-11-30）**：① L1 检测补 §17.7 的「互为对端不算死锁」排除（复用 `channel.rs` 的 `try_pair_send`/`try_pair_recv`，零副作用）；② `pop_scope` 内加同 scope 的 L1 判定（第一次排干**之后**、强关通道**之前** ⇒ 不与 X-24「先放行再兜底」打架）⇒ 无人 `AWAIT` 的死锁现在报 **E0065**、exit 1。

**SR-016**｜AWAIT 驱动循环在「同作用域仍有 socket/async 停泊兄弟」时过早放弃 ⇒ 误报 E0053 —— `lib.rs:11828-11864`（socket/async 分支只检查目标自身是否停泊）。服务器常态（worker `RECV(ch)` 等连接 handler 喂值）下循环不 pump 就绪队列直接 break；与排干循环的 `socket_waiter_count() > 0` 口径不一致。修法：目标非 socket/async 停泊时，若存在任意等待者则 pump 后 continue。**确认（代码路径）；建议服务器型夹具复证**。
  - ✅ **已修（2026-11-30）**：AWAIT 驱动循环的 socket/async 分支由「只看目标自身」改为**全局** `socket_waiter_count()/async_waiter_count()`（与排干循环字面同款）⇒ 服务器形态（worker 停泊通道 + server 停泊 socket）不再误报 E0053。⚠ 取舍：原本靠 E0053 快速失败的程序改为**等 socket 事件**（socket 等待方可被唤醒 ⇒ 不满足 §17.1 的 E0053 前提）。

### 标准库核心面（A6）

**SR-017**｜成员 `FORMAT` / `FORMAT_NAMED` 的字典实参渲染把键序改写成字典序，与全局内建 `FORMAT` 分叉且未按「刻意分歧」体例登记 —— `impl/crates/wlwl-std/src/format.rs:149-181`（走 serde_json `Map` 迭代）、`:505-511`（经 `wrap` 进 serde_json 中间表示；workspace 未启用 `preserve_order` ⇒ BTreeMap 字典序）。标准库册 §4 明文「本成员与全局内建 FORMAT 是**同一个函数**」，渲染以 §2.5/§10.7 的 `STR` 口径 = **插入序**为准；§4.1 只登记了 RESULT 渲染一条刻意分歧。同仓 io.rs 的 PRINT 已把同款问题修掉（io 侧 F-01），format 未跟进；`format_contract` 无键序断言。修法：迁出 `wrap` 直通 `Value` 渲染（照 io 先例），或按 §4.1 体例登记分歧并钉两路输出。**确认**。
  - ✅ **已修 2026-11-30**：成员渲染迁出 `wrap` 直通 `Value`（插入序），保住 §4.1 差异与闭包 E0030。契约 `format_key_order_contract` 14 例。

**SR-018**｜`UNIQ` 仍是 O(n²)，违标准库册 §5.3 的规范性复杂度条款，且旧豁免注已失效 —— `impl/crates/wlwl-std/src/collection.rs:620-634`（`out.iter().any(values_equal)` 线性扫描）。§5.3 明文「依赖 DICT 的成员（UNIQ / GROUP_BY / DEDUP_BY / KEY_BY）整族代价**必须**是 O(n) 期望」；规范实现注把平方级归因于字典线性扫描并承诺「字典改哈希索引后整族随之达标」—— 该前提已随 X-04 兑现，GROUP_BY/DEDUP_BY/KEY_BY 均已 `HashMap` 达标，但 UNIQ 的平方来源是**它自己的去重扫描**（不走字典）。代码注释诚实承认「把 UNIQ 做成线性是一次独立的设计裁决」，但**一致性册 §5.4 没有这条登记** ⇒ 现状是靠一条已失效的实现注悬置硬条款。修法：二选一 —— ① 给 `Value` 定哈希语义（处理 NaN / `1` vs `1.0`）立项收敛；② 按 §5.4 体例显式登记「UNIQ 仍呈平方级」并给收敛路线。**确认（已复读）**。

### 文本/安全面（A7）

**SR-019**｜`HTML_SANITIZE_SCRIPT` 对含 INTEGER/INSTANCE 键的字典产生原生诊断，违 §13.4「没有任何值能让它出错」—— `impl/crates/wlwl-std/src/sanitize.rs:124-127` → `json.rs:488-491`（`value_to_json` 对字典键写死 `Value::String` 否则 `Err(bad(...))`）。语言层合法字典键含 INTEGER/INSTANCE（§2.1 明列三型，`dict_key_type_gate` 放行）⇒ **合法值**得到 E0030。`sanitize_contract` 的 SCRIPT 段只喂字符串键容器，照不到该角。修法：① 成员内先把非 STRING 键按 §2.1 序列化成 JSON 对象键；或 ② 走一致性册登记为已定义例外；或 ③ 复用 `std.json::STRINGIFY` 的既有边界。**确认**。
  - ✅ **已修 2026-11-30**：INTEGER 键 ⇒ 十进制文本；INSTANCE 键 ⇒ 稳定 display 文本 + 冲突 `#2`。契约 `sanitize_script_dict_key_contract` 13 例。

### 扩展机制 / CLI（A8）

**SR-020**｜扩展 FFI 边界：`text.len() as u32` 截断可致堆溢出 —— `impl/crates/wlwl-ext/src/registry.rs:236-249`。`host_alloc(text.len() as u32 + 1)` 按**截断后**的 u32 分配，`copy_nonoverlapping(..., text.len())` 按**全量** usize 拷贝 ⇒ 实参 JSON ≥ 2³² 字节时堆溢出。触发需 4 GiB 实参（可达性低），但属信任边界上的真实内存安全缺陷。修法：分配前判 `text.len() > u32::MAX - 1` ⇒ 报 E0030；不改 ABI。**确认（已复读）**。
  - ✅ **已修 2026-11-30**：分配前判 `len > u32::MAX-1` ⇒ E0030（不改 ABI）。

**SR-021**｜Windows 依赖项 DLL 搜索顺序仍含 CWD/PATH，注释高估了防护 —— `impl/crates/wlwl-ext/src/dynlib.rs:74-92`。`LOAD_WITH_ALTERED_SEARCH_PATH` 只把「应用程序目录」替换成「DLL 目录」；**依赖项**解析仍按标准顺序走 CWD 与 PATH ⇒ 主 DLL 本体（绝对路径）不可劫持，但扩展依赖的库可被 CWD/PATH 同名 DLL 劫持 —— 注释「CWD 里放一个同名 DLL 劫持不了它」与实际语义不符。修法：改用 `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32`（KB2533623），或在注释与扩展文档如实写明残留搜索面。**确认**（Microsoft 文档语义明确）。
  - ✅ **已修 2026-11-30**：改用 `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR \| SEARCH_SYSTEM32` + 旧系统回退；不实注释已订正。

---

## 6 P2（38 条）

> 一行一条：编号｜标题 —— 位置；一句话；修法方向。

### A1 词法/语法/AST/Formatter

- **SR-022**｜`expect_specific` 每次调用无条件 `clone` + `format!` —— `parser/lib.rs:630-631`、`:775`。解析主通道每个标点白付一次 Debug 格式化分配。修：`actual` 移入错误分支、判别匹配用 `mem::discriminant`。
  - ✅ **已修 2026-12-08（零行为改动）**：真实坐标 `impl/crates/wlwl-parser/src/lib.rs:663-720`（⚠ **报告原坐标 630-631 / 775 有误**）。改法照原方向落地：① 判别式比较直接看 `self.peek()`（`mem::discriminant` 只看变体标签）⇒ **不再 `clone()`**；② 「实际 token」的调试文本**只在错误分支**才物化。⚠ 实测形态：同文件 **69 个** `expect_specific` 调用点，**每一次**都白付一次 `format!` 分配（哪怕匹配成功）—— 这就是「每个标点白付一次」的落地形态。
  - **确定性工作量计数**（**线程局部**，照 `wlwl_ast::stable_work_counters` 体例；**不看墙钟比值**，D13-092）：`wlwl_parser::ParserWorkCounters { expect_calls, debug_formats }`，计量点收在**格式化原语内部**。**契约**：`impl/crates/wlwl-parser/tests/sr022_expect_specific_contract.rs`（3 例）—— ① 成功路径 `expect_calls > 0`（**证明计数器是活的**：否则「0 次格式化」可能只是计数器没接上）且 `debug_formats == 0`；② 失败路径 `debug_formats == 1` 且诊断报文**仍然**指名实际 token（重构没改报文）；③ 计数器可复位。**负向验证**：把 `expect_specific` 改回缺陷形态（无条件物化）⇒ 成功路径的 `debug_formats` 由 0 变 **27**（= 调用次数）⇒ **必红**；复原后 3/0 绿。
- **SR-023**｜`render_float` 对非有限浮点输出 `inf.0`，fmt 输出不可再解析 —— `formatter/lib.rs:379-386`；入口可达（`"1e999".parse::<f64>()` = Ok(inf)，lexer :462-471）。`fmt --check` 会把这类文件判偏离。修：非有限浮点显式拒绝并给诊断。
  - ✅ **已修 2026-12-08（裁决：**不改语言语义**，只修渲染）**：真实坐标 `impl/crates/wlwl-formatter/src/lib.rs:508-515`（⚠ **报告原坐标 379-386 有误**）。⚠ `wlwl-formatter` **只依赖 `wlwl-ast`**、`format() -> String` ⇒ **没有错误通道** ⇒「显式拒绝并给诊断」这条修法**在现架构下无处安放**（要改 `format()` 的返回类型 = 改公共面 + 波及 CLI 的 `fmt` 命令）。
  - **裁决与依据**：缺陷本体是「**`wlwl fmt` 的输出不可再解析**」（`inf.0` 被词法层读成标识符 ⇒ `E0020` ⇒ **`wlwl fmt` 把能跑的程序改成了不能跑的**）⇒ 改渲染即可，不必改语言。`±inf` 的**源码形态**取 `1e309` / `-1e309`（双精度溢出成 `inf` 的**最小**指数 —— `1e308` 仍是有限值）⇒ 渲染结果**能被解析器读回成同一个 `±inf`** ⇒ 格式化器仍幂等、程序含义不变。⚠ **不改语言语义** ⇒ `1e999` 仍编译、仍等于 `inf` ⇒ **零规范偏差**（语言核心册 §1.7 对浮点字面量越界**无条款**；§1.6 的「整数越界 ⇒ `E0001`」是**另一条**规则，不外推）。
  - **共用一份实现**：字面量的源码渲染**下沉到 `wlwl-ast`**（新模块 `wlwl-ast/src/source.rs`：`quote_string` / `render_float` / `literal_to_source`）⇒ 格式化器改为调用它（`wlwl-ast` 是叶子 crate，格式化器依赖它；反向依赖会成环）⇒ **两份互不一致的渲染实现合并成一份**（顺带消掉 SR-028 的重复面）。
  - **契约**：`impl/crates/wlwl-formatter/tests/sr023_nonfinite_float_contract.rs`（3 例）—— ① `1e999` 的格式化输出**能读回**、读回值恒为 `+inf`、输出**幂等**、输出**不含裸 `inf`**；② `-1e999` 同款；③ 有限浮点**逐字节不变**（`1.5` / `2.0`）。另加 `impl/crates/wlwl-lexer/tests/no_float_literal_is_nan_contract.rs`（2 例）钉住「**词法层产不出 `NaN`**」这条不变量（格式化器对 `NaN` 是 `expect` —— 靠这条不变量兜底）。**负向验证**：把 `render_float` 改回缺陷形态 ⇒ 输出变成 `LET(x, inf.0)` / `LET(x, -(0, inf.0))` ⇒ **必红**；复原后 3/0 + 2/0 绿。
- **SR-024**｜`stable_tree` 逐节点整子树序列化 + 逐子树重扫 ⇒ O(n²) 哈希成本 —— `ast/stable.rs:82-103`、`:230-235`。万节点级 doc-id 生成开销显著。修：自底向上复用子结果。
  - ✅ **已修 2026-12-07（自底向上复用子结果）**：整棵树的**值树只建一次**；每个节点只序列化**自己那部分**（子节点槽位临时换成占位串），子节点的规范化文本**自底向上复用**（片段共享、不复制）⇒ 序列化 / 重扫工作量降到 O(n)。⚠ **摘要字节一个都没变**：每个节点的 `hash` 仍覆盖**整棵子树**（改任何后代都改摘要 —— 这是 `wlwl ast` 以 `ast_schema_version "0.4.0"` 对外发布的**可观察行为**）⇒ 摘要字节总量仍是 O(n·d)，**那是语义决定的固有下界，不是本次缺陷**；本次消掉的是「同一份字节被**反复**序列化 / **反复**重扫」那一份。
  - **确定性工作量计数**（**线程局部**，照 `wlwl_value::ValueWorkCounters` 体例；**不看墙钟比值**）：计量点收在 `strip_spans`（值树重扫）/ `canonical_text`（规范化文本物化）/ `hash_canon`（喂进 SHA-256 的字节数）三个**原语内部**。**我独立复跑的实测读数**：N=1000 ⇒ `value_nodes_scanned=4902`（≈4.9×N）、`canonical_bytes_serialized=83759`（≈84×N）、`hashed_bytes=1093676`（≈1094×N）；N=10000 ⇒ `49698`（≈5.0×N）、`855346`（≈86×N）、`33398106`（≈3340×N）⇒ **重扫与重复物化都是线性**（守卫上界 `≤8×N` / `≤128×N`），**摘要字节按深度增长**（守卫下界 `hashed_bytes ≥ canonical_bytes_serialized`）。
  - **两个契约**：`impl/crates/wlwl-ast/tests/stable_work_guard.rs`（工作量线性性；四个计数器各有**下界 > 0** 断言；测量跑在 256 MiB 栈的大线程上，因为旧实现的树深 Θ(n)）与 `impl/crates/wlwl-ast/tests/stable_byte_identity.rs`（**摘要逐字节不变**，基线是修复前抓的）。**门禁**：`cargo test --locked -p wlwl-ast` **94 passed / 0 failed**（含两份新守卫）；我独立复跑两份守卫均绿。
  - ⚠ **「修复前」那一侧我未独立复现**（要回退整份实现才能测）⇒ 标为**未独立复核**；「修复后线性」这一侧是我实测的。⚠ `sha256.rs` 是**扩展仓内已有的**实现（本次只加**流式**接口），未重复造轮子。
- **SR-025**｜数组/字典/模式/子句表/导入名表接受尾逗号，接受面超出附录 A.2 且族内口径不一 —— `parser/lib.rs:2580-2584`、`:1177-1199`、`:1803-1810`、`:2085-2091`。修：登记为宽容扩展或统一收紧（报 E0012）—— 属裁决项。
  - ✅ **已修 2026-12-07（裁决：统一收紧，报**既有 `E0012`**，零新增码）**：附录 A.2 的六个列表产生式（`ArrayLit` / `DictLit` / `ClauseArray` / `name_array` / `ArrayPattern` / `DictPattern`）一律把元素表写成 `X { "," X }` ⇒ **逗号只作分隔符、终结不了列表** ⇒ 尾逗号**没有产生式**。**逐处核实后的处置**：数组字面量 · 字典字面量 · 数组模式 · 字典模式 · `MATCH` 子句表 —— 由**接受**改为**拒绝**（`E0012`，诊断指向那个逗号）；导入名表（`IMPORT`/`EXPORT`/`SEALED`）**本就拒绝** ⇒ 只把诊断码由 `E0010` **对齐**为 `E0012`（接受面不变）。⚠ `E0012` 的静态提示语是「missing `,` between arguments」，对尾逗号**不适用** ⇒ 新增 `err_trailing_comma()` 挂**贴题 note**（**仍是既有码**，不新增）。⚠ **有意保留的族边界**：`MATCH` 子句的**体**不是列表（`Clause = "[" Pattern "," Expression "]"`）⇒ `[1, "a",]` 里那个逗号仍报 `E0011`；圆括号族（`F(1,)`）仍报 `E0010`（不在本条范围）。
  - **契约**：`impl/crates/wlwl-parser/tests/sr025_026_parser_contract.rs`（**14 例**，含一条**机器守卫**逐字比对附录 A.2 的六条产生式 ⇒ 规范一改测试先红）。**负向验证**：五处改回缺陷形态 ⇒ **3 例必红**（`expected a parse error, but the source parsed: "LET(x, [1, 2,]);"`），而 SR-026 的 4 例**保持绿** ⇒ 两族互不串味；复原后 14/14 绿。
  - **门禁**：`cargo test --locked -p wlwl-parser` **222 passed / 0 failed**（基线 208 + 新 14）；我**独立复跑**契约 **14 passed / 0 failed**。**回归核查**：全仓 `.wll` 与各 crate 测试**无一处**依赖尾逗号（唯二命中是 `json_contract.rs` 里的 JSON 字符串，不走本解析器）。
  - ⚠ **简报坐标的标签对不上**（坐标本身对）：原记 `:1177-1199` 标「字典字面量」实为**模式**函数（字典臂 + 数组臂）、`:1803-1810` 标「模式」实为 **`MATCH` 子句表**、`:2085-2091` 是**导入名表** ⇒ 逐处重新归位后是**六处**（模式拆两臂）。
- **SR-026**｜字节串字面量作模式被拒（E0010），附录 A.2 的 `Literal` 含 `bytes_lit` —— `parser/lib.rs:1132-1140`。修：pattern 臂折叠 BytesLit 或登记差异。
  - ✅ **已修 2026-12-07（裁决：折叠 `BytesLit` 进模式臂）**：附录 A.2 `:2640` 的 `Literal` **含** `bytes_lit`、`:2653` 的 `Pattern` **含** `Literal` ⇒ 修前实现比附录**窄** ⇒ 本条**补齐**。脱糖形状**逐字沿用 §1.8**：字节串在语法分析阶段脱糖成 `ARRAY[INTEGER]`（元素为各字节整数值）⇒ 模式位用**同形**脱糖（`Pattern::Array([Literal(Integer(b))…])`）⇒ 匹配按 §7.2 结构匹配 + §2.4 深度相等（数字跨类型）走，**逐字节**比。**无新类型、无新 AST 节点、未改求值器**。覆盖面：模式位（`MATCH` 子句模式 / `LET` 解构模式 / 数组模式元素位）+ 字典模式**键位**（键位备「模式读法」与「表达式读法」两解）。
  - ⚠ **字典模式键位仍有既存偏窄**（附录 A.2 说键是 `Expression`，实现只收字面量类形态，如 `["a"+"b": v]` 仍被拒）—— **不在本条裁决内，未顺手放宽**（记为待办）。
  - **契约**：同上文件（字节串 4 例 + 脱糖同形 1 例 + 规范前提守卫 2 例）。**负向验证**：改回缺陷形态 ⇒ **3 例必红**（`expected pattern, got BytesLit([65, 66])`），SR-025 的 8 例**保持绿**；复原后 14/14 绿。**端到端读数**：`MATCH(b"AB", [[b"AB","hit"]], "no")` ⇒ 命中；`MATCH([65,66], …)` ⇒ 命中（§1.8 同形）；不同字节 / 长度不同 ⇒ 不命中；空字节串可用；exit=0。
- **SR-027**｜裸 CR 文件的行号计数不增（`bump` 只认 `\n`），诊断全部报 line 1 —— `lexer/lib.rs:255-265`。修：`\r`（且下一字节非 `\n`）也进位行号。
  - ✅ **已修 2026-11-30（账目回填 2026-12-06）**：随 P1 批以「**SR-007b**」之名落地 —— `wlwl-lexer/src/lib.rs:270-287` 的 `bump()` 对裸 `\r` 进位、用 `prev_cr` 状态机保证 CRLF 只进位一次；契约 `lexer_crlf_and_span_contract`（17 例）含 CR-only 行号例。⚠ 本条此前**漏标**，本次回填。
- **SR-028**｜AST 公开 `Display` 不转义且插值走 `{:#?}`，产出非法文本；两处文档不变量/注释失真 —— `ast/lib.rs:176-198`、`:56-57`、`:74-79`。修：Display 复用 formatter 渲染或降级为 Debug 别名；订正注释。
  - ✅ **已修 2026-12-08（裁决：**降级为 Debug 别名** + 另给显式源码 API）**：真实坐标 `impl/crates/wlwl-ast/src/lib.rs:176-198`（✔ 报告坐标正确）。「Display 复用 formatter 渲染」**不可行**：`wlwl-formatter` 依赖 `wlwl-ast`（反向依赖会成环）⇒ 改为 ① `Display` **降级为 Debug 别名**（形状一眼可辨：诊断用，不是源码）② 新增 `Literal::to_source() -> Option<String>`（**可再解析**的源码形态；`Interpolated` 与 `NaN` ⇒ `None`）③ 字面量的源码渲染**下沉到 `wlwl-ast::source`**（与 SR-023 共用一份）。
  - **两处注释失真已订正**（均为**实测**）：① `:56-57` 说「单文本退化形态由解析器归一成 `Literal::String`」—— 与 `wlwl-parser` 的 `parse_string`（`:2631-2634`）**直接矛盾**（它**始终**产出 `Interpolated`，其文档明写「single-text degenerate case is preserved as-is」）⇒ 失真；② `:74-79` 的 `TypeExpr` 文案既含**陈旧阶段号**（「Phase 3 → post-Phase 4」）又把文法写成**尖括号**（`ARRAY<INTEGER>`）—— 而语言核心册 §2.6 第 1 条明文「**容器类型用方括号，不用尖括号**」、第 2 条「`DICT<STRING, INTEGER>` 是**响亮的语法错**（`E0011: expected ')', got Gt`）…**本规范不承认这两种形式**」⇒ 失真。⚠ 同一文件另有两处 **GBK 乱码**（`spec §8.2` 被读成 `spec 鎼?.2`、`→` 被读成 `閳?`）⇒ 一并修掉，并加**乱码守卫**（签名 = CJK 字符紧跟 `?`）。
  - **连带修掉的同族缺陷**：`TypeExpr::display()` 渲染的**正是**尖括号 ⇒ 渲染结果**不可再解析**（`wlwl-parser` 自己的注释记着这个坑：再 parse 直接 `E0010`）；而本文件自己的文档写着该方法的用途是「**round-trips the parser**」⇒ 改用**方括号**（与解析器同形）。⚠ **破坏性变更**：`impl/crates/wlwl-ast/tests/api_surface.rs` 的**四条**断言翻转（原先钉住尖括号形态）⇒ 已按一致性册 §3.2 申报（`CHANGELOG.md`）。
  - **契约**：`impl/crates/wlwl-ast/tests/sr028_literal_source_contract.rs`（8 例）—— ① `Display` 输出 == `Debug` 输出（诊断形状，非源码）；② `to_source()` 的文本**能被解析器读回成同一个字面量**（9 个字面量逐个回读，含 `"` / 换行 / `$` 三个转义敏感形态）；③ `Interpolated` / `NaN` ⇒ `None`；④ 负数的源码形态是 `-7`（读回是**一元减号调用** —— §1.6 的实现注 ⇒ **同值不同节点**，这条把差异钉死）；⑤ `TypeExpr::display()` 用方括号且**能被解析器读回**；⑥ `src/lib.rs` **无 GBK 乱码**。**负向验证**：`Display` 改回缺陷形态 ⇒ 「Display == Debug」**必红**；`TypeExpr::display()` 改回尖括号 ⇒ **两条必红**；复原后 8/0 绿。

### A2 求值器核心

- **SR-029**｜NaN 比较口径偏离 IEEE：`<=(NaN,NaN)` / `>=(NaN,NaN)` 返回 TRUE —— `lib.rs:7310-7318`（`partial_cmp.unwrap_or(Equal)`）。修：无序 ⇒ 全 FALSE，或按 §18.5 体例成文声明口径。
- **SR-030**｜`INT` 对恰为 2^63 的 FLOAT 差一漏判：饱和转型成 `i64::MAX` 而非 E0035 —— `lib.rs:1924-1936`（`> i64::MAX as f64` 应为 `>=`，且注释里「wrapping cast ⇒ i64::MIN」的说法已过时）。
  - ✅ **已修 2026-12-08（主控亲手做）**：上界判据 `>` 改 **`>=`** —— `i64::MAX as f64` **精确等于 2^63**（f64 装不下 `i64::MAX` 本身）⇒ 那个**恰好等于上界**的值被旧的 `>` 判成「在范围内」⇒ 落到 `*f as i64`，而 Rust 的 `as` 是**饱和**转换（**不是**回绕 —— 旧注释的「wrapping cast ⇒ i64::MIN」早已过时）⇒ **静默得到 `i64::MAX`**、无 E0035。**下界不动**：`i64::MIN as f64` 精确等于 `-2^63`，而 `-2^63` **是合法的 i64** ⇒ 必须用 `<` 才不误拒它。
  - **契约**：`impl/crates/wlwl-eval/tests/sr030_int_boundary_contract.rs`（**6 例**：2^63 必报 E0035 · −2^63 仍合法 · 2^63−1024 仍合法 · ±Inf 与 2^64 仍 E0035 · 向零截断不变 · 非 FLOAT 分支不变）。**负向验证**：`>=` 改回 `>` ⇒ 判别性那条**必红**（它静默饱和）⇒ 复原后 6/0。
- **SR-031**｜`REPEAT` / `PAD_*` 对超大 n 直接分配 ⇒ allocator abort（非 panic、无诊断、退出码无归属）—— `lib.rs:2086-2122`。修：`n * len` 超阈值报 E0035，或登记口径。
  - ✅ **已修 2026-12-08（裁决：**标定上限 + 既有 `E0035`**）**：真实坐标 `impl/crates/wlwl-eval/src/lib.rs:2118-2174`（`builtin_repeat`）、`:2176-2215`（`pad_with`）、`:2218` / `:2243`（两个 `PAD_*` 门面）、`:2115`（`MAX_STRING_BYTES`；⚠ **报告原坐标 2086-2122 略偏** —— 那是**修复前**的行号）。
  - **两格判定，都在分配之前**：① `n × len` 溢出整数域 ⇒ `E0035`（语言核心册 §2.2：整数运算溢出抛 `E0035`）；② 结果字节数超出**上限** ⇒ 同样 `E0035`。⚠ 修复前是 `s.repeat(n)` ⇒ 分配失败走 `handle_alloc_error` ⇒ 进程 **abort**（不是 panic、没有诊断、退出码无归属）⇒ §11「失败可见」被破坏；`PAD_*` 同款（还多一处：`String::with_capacity(n)` 先按 n 预留）。
  - **上限值不另立第三个数字**（D13-021 的做法）：`wlwl_eval::MAX_STRING_BYTES` = **`wlwl_std::compress::MAX_DECOMPRESSED`**（**64 MiB**）—— `std.fs` 的 `MAX_WRITE_BYTES` 就是这么写的（`std.compress` 那条口径是「语言值里一个字节数组能有多大」的**唯一**口径）。⚠ **规范侧无对应条款**（语言核心册 §10.5 的 `REPEAT` / `PAD_*` 只有签名、**没有失败列**）⇒ 这是**实现自定**的护栏（同 `MAX_CALL_DEPTH` 的体例）⇒ **登记为差异项**（规范侧需补一行，见 §11.1）。
  - **顺带修掉的同族挂死**：`REPEAT("", 10^18)` 的结果恒为 `""`，但修复前要**跑 10^18 圈**空串拼接 ⇒ 近乎不返回（那不是 abort，是挂死）⇒ 空串**短路**（O(1)）。
  - **契约**：`impl/crates/wlwl-eval/tests/sr031_repeat_pad_limit_contract.rs`（7 例）—— ① 上限常量**同值同源**（`MAX_STRING_BYTES == wlwl_std::compress::MAX_DECOMPRESSED == 64 MiB`）；② 超大重复次数 ⇒ `E0035`；③ 超出上限 ⇒ `E0035`（报文含 `exceeds`）；④ `PAD_START` / `PAD_END` 超大目标 ⇒ `E0035`；⑤ 字节数算不出来 ⇒ `E0035`；⑥ 空串短路 ⇒ `""`；⑦ 正常规模**逐字不变**（`REPEAT("ab",3)` / `PAD_START("hi",5,"*")` / 负数 `PAD` 不改动 / 负重复次数仍是 `E0030`）。**负向验证**：把上限判定去掉（回到缺陷形态）⇒ `REPEAT("ab", 100000000)` **真的分配 200 MB 并返回 Ok** ⇒ 「必须报 `E0035`」**必红**（是断言失败、**不是** abort ⇒ 负向验证本身安全）；复原后 7/0 绿。
- **SR-032**｜`CONCAT(String,String)` 返回码点数组（§18.3 明文 CONCAT 是两数组连接，非字符串拼接）+ `INDEX(String)` 用字节位置（其余字符串下标全为码点坐标）—— `lib.rs:2926-2931`、`:2995-3012`。是否属「保留的兼容行为」未见于登记。修：报 E0030 / 换码点坐标，或登记。
  - ✅ **已修 2026-12-07（裁决：收敛到规范口径）**：① `CONCAT` **删掉 `(STRING, STRING)` 那一支** ⇒ 两个字符串实参落到既有类型错分支 ⇒ **`E0030`**（**零新增码**）；错误文案同步收窄为「expected (ARRAY, ARRAY)」（原来那句「or (STRING, STRING)」正是被删的宽松路径的自述）。② `INDEX(String)` 由**字节偏移**改为**码点坐标**（`s[..byte_off].chars().count() + 1`，1-based；`find` 给的字节偏移必落在字符边界上 ⇒ 切片安全）。规范依据：§18.3 / §10.4（`CONCAT` 是两数组连接，字符串拼接走 `+`）· §4.5（字符串整数索引**按码点**）· 标准库册 §6（下标是码点不是字节）⇒ 与 `LEN` / `INDEX_GET` 的 `s[i]` / `SUB` / `PAD_*` / `INDEX_OF` **全族对齐**，消除同族两套语义。
  - **迁移写法**：字符串拼接 `CONCAT(a, b)` → **`+(a, b)`**；数组连接 `CONCAT(a, b)` **不变**；`INDEX("héllo", "l")` 的返回值由 **4（字节）** 变为 **3（码点）**。
  - **契约**：`impl/crates/wlwl-eval/tests/sr032_035_037_semantics_contract.rs`（**29 例**，三条合表）。**门禁**：我独立复跑契约 **29 passed / 0 failed**；`cargo test --locked -p wlwl-eval --lib` **922 passed / 0 failed**（含被翻转的既有内嵌用例 `b12_concat_array_and_string` ⇒ 从「钉旧行为」改成「钉新行为」）。
- **SR-033**｜求值热路径无谓深拷贝：变量读 clone 整值（Array 深拷）、每次调用克隆全部 caller 作用域表、闭包创建克隆全环境 —— `lib.rs:9457` + `wlwl-value/lib.rs:1736`、`:12547`、`:9657`。大数组在循环里每读一次深拷一次。修：Array/String 走 `Rc` + 写时复制（字典已是该形状）；调用帧共享。
- **SR-034**｜闭包捕获环境构成 Rc 强引用环（f → env(全局 scope) → cell(f) → f），顶层递归函数按份泄漏环境 —— `lib.rs:9654-9658` + `wlwl-value/lib.rs:1525-1528`。长驻程序按全局绑定数放大。修：特定绑定降 `Weak` 或登记为已知偏差。

### A3 错误模型

- **SR-035**｜模块顶层静默吞掉 `Signal::Return`（与程序顶层行为不一致）—— `lib.rs:9376-9387`。同一形态走程序入口报 E0102/E0014，走模块加载成功。修：对 Return 至少报 E0014，或登记为 IMPORT 转发的有意设计。
  - ✅ **已修 2026-12-07（裁决：修）**：`eval_module` 现在**逐字镜像程序顶层**（`eval`）的信号裁决：① `RETURN <ERR 载荷>` ⇒ **`E0102`**（§8.5 顶层逃逸；程序顶层**先判载荷再判信号**，模块路径照抄同一优先级）；② `RETURN <其它值>` ⇒ **`E0014`**（§6.4「RETURN 用在函数之外」）。⚠ 原注释声称「模块顶层返回 ERR 是可以的，`IMPORT` 站点会看到这个 ERR 并按 §12.6 透明传播」—— **与实现事实不符**：`eval_module` 返回 `WlwlResult<()>`，`Signal::Return` 里装的载荷**在此被丢弃**，`IMPORT` 站点**看不到**任何东西 ⇒ 那条「传播」**从未发生** ⇒ 本条是**收口**（此前模块加载静默成功、`RETURN` 之后的语句不再执行）。**契约**：同上文件（`sr035_program_top_level_return_codes_are_the_baseline` / `sr035_program_top_level_break_is_still_e0014` / `sr035_return_inside_a_function_is_unaffected`）**29 例绿**（我独立复跑）；`wlwl-eval --lib` **922/0**。
- **SR-036**｜X-31 措辞残留：`EXPECT_ERR` 两处注释仍写「OK(载荷)」，代码已是 OK(整个 ERR) —— `wlwl-std/src/test_native.rs:12`、`:99-105`。防下一个读者按旧措辞「修」代码。
  - ✅ **已修 2026-12-06**：实测残留 **7 处**（报告只记 2 处）—— `test_native.rs` 2 处 + `wlwl-std/src/lib.rs:329-330` + `wl/std/test.wll` 3 处 + `wlwl-eval/tests/test_contract.rs:7`；全部改成 `OK(x)`（`OK` 分支里装的是**整个 `ERR` 值**，依一致性册 X-31 / 总纲 D-25）。零行为改动。
- **SR-037**｜`PANIC(msg)` 不校验 `msg` 是 STRING/DICT（§8.4「必须是」）—— `lib.rs:9716-9725`；同族 `ERR(e)` 有 E0030 校验。违例诊断码规范未定 ⇒ 修法或登记需一次口径确认。**疑似**（条款歧义）。
  - ✅ **已修 2026-12-07（裁决：复用既有 `E0030`）**：`PANIC(msg)` 校验 `msg` 是 STRING/DICT，违例报 **`E0030`**（**零新增码**；照抄同族 `ERR(e)` 的既有校验体例 ⇒ 不留两套口径）。**契约**：同上文件（`sr037_panic_accepts_string_and_dict` / `sr037_panic_rejects_non_string_dict_payloads` / `sr037_err_payload_type_gate_is_unchanged`）**29 例绿**（我独立复跑）。
- **SR-038**｜`W0001` 枚举注释陈旧（仍写 "undefined name (read)"，实际发射点全是清单体检）—— `wlwl-error/lib.rs:208`。
  - ✅ **已修 2026-12-06**：注释改为「清单体检：`wlwl.toml` 不可用 / `[features]` 未知键 / 值形状非法（位置 `0:0`）」。实测 `wlwl-parser` 全仓**无** `W0001` 发射，「未定义名字」是运行期 `E0020`（`wlwl-parser/src/lib.rs:42`）。✅ **同族已修（2026-12-06 第二批）**：实测同族共 **3 处** —— `wlwl-types/src/diag.rs:30-32`、`wlwl-types/src/check.rs:17-18`、`wlwl-cli/src/lsp.rs:178-182`，全部订正为「`wlwl_parser::lint` 只发 `W0010`/`W0011`/`W0012`；`W0001` 是 `wlwl-cli` 的清单体检码（`collect_static_diagnostics` → `load_features`，位置 `0:0`）；未定义名字是运行期 `E0020`」。

### A4 并发

- **SR-039**｜取消不清通道等待登记（H.4.3 偏差）：可与已取消任务「配对」、同步通道 buf 残留值 —— `runtime.rs:1794-1845`（清 socket/async/定时器，独缺通道分支；有测试把旧行为钉成故意）。修：`cancel_suspended_task` 按 YieldReason 调 `channel.remove_waiter`；同步更新钉旧行为的测试。
  - ✅ **已修 2026-12-08**：**坐标订正** —— `runtime.rs:1794-1845` 实为 `expire_deadlines`；`cancel_suspended_task` 实际在 `runtime.rs:1930`。改法：补上**通道**这一支（按 `YieldReason::ReceivingOn/SendingOn` 取 `(通道 id, 方向)`，在 `:1996` 调 `c.remove_waiter(task_id, dir)`；发侧同步摘 `sender_waiter_values`）⇒ 与同一条里 socket/async/定时器三支同款，依据**并发册附录 H.4.3**。
  - ⚠ **改的是哪条「钉旧行为」的测试**：`runtime.rs:2899` `cancel_suspended_task_transitions_to_cancelled` —— 它原来钉「取消**不**弹通道等待者」，注释写「that's the channel-close path's job」；**那条注释把两件事混成了一件**：「通道**关闭**时清空该通道**所有**等待者」是 `Channel::close` 的职责，而「**单个任务**被取消时清**它自己**的登记」是 H.4.3 对取消的规定 ⇒ 旧断言钉的是缺陷，已改为断言等待名单为空并写明原理由与为何现在是错的。
  - **可观察变化（§3.2 申报用）**：① 被取消的停泊任务**不再**与后来的对端配对（对端改为停泊/等待，而不是收下一个「交给死任务」的值）；② 停泊**发送方**被取消时其值**不再留在通道里**（后来者不会收到本不该存在的值）。若某程序依赖旧读数（如指望从被取消的发送方取值）⇒ 改为「取消前先交接」或「缓冲通道 + 显式 `CHANNEL_CLOSE`」。
  - **契约**：`impl/crates/wlwl-eval/tests/sr039_040_041_runtime_contract.rs`。**负向验证**：撤掉那三行清理 ⇒ **4 条必红**（收侧登记未清 / 发送侧残留值未清 / 死任务仍被当作对端 / 作用域退出硬清理未清），3 条对照组保持绿。
- **SR-040**｜已取消作用域里 `SPAWN` 的新任务不继承取消 —— `lib.rs:5003-5007`（`register_task` 返回的 `was_cancelled` 被丢弃）。修：`was_cancelled` ⇒ 对新句柄 `request_task_cancel`。
  - ✅ **已修 2026-12-08**：**坐标订正** —— 丢弃点在 `lib.rs:5041-5045`（`sc.register_task(handle);` 返回值未用）。⚠ 该文件属**并行 agent 的独占面** ⇒ 未碰；改在**授权文件内**的等价位置：`runtime.rs:675` `Scheduler::push_task` —— 新任务进表时读**登记用的那个作用域**（`current_scope`，与 `lib.rs` 登记、`parent_scope` 取值同源）的 `Scope::cancelled`，为真则给新任务置 `cancel_requested`（`:686`）⇒ 与「`was_cancelled` ⇒ `request_task_cancel`」**读同一张表的同一个标志**，效果等价；两条路径**幂等**（重复置标志无害，`enqueue` 去重 ⇒ 无重复唤醒副作用）。
  - **依据**：并发册 §17.3（取消自顶向下传播、协作式生效）⇒ 新任务只继承**标志**，由 `run_one_task` 入口这个检查点转终态（与 `request_task_cancel` 同口径）。**可观察变化**：被 `TASK_CANCEL_PARENT()` 取消的作用域里，**之后**再 `SPAWN` 的任务**不再执行其函数体**（此前会跑完）⇒ 用「取消后再派一个清理任务」手法的程序须改为在**取消之前**派发或放到未取消的作用域。**契约**：同上文件（2 条行为层 + 1 条机制层）。**负向验证**：撤掉继承逻辑 ⇒ **2 条必红**（行为层读数由 `0` 变 `1`），活着作用域那条保持绿。
- **SR-041**｜`force_cancel` 的非停泊分支不 `wake_dependents`（防御性缺口）—— `runtime.rs:960-964`。当前两轮排干使该分支实际不可达。修：补一行 wake。
  - ✅ **已修 2026-12-08**：**坐标订正** —— 代码里**没有** `force_cancel` 这个函数；等价物是 `force_cancel_scope_children` 的非停泊分支，原 `runtime.rs:1052-1056`。改法：`:1099` 补一行 `self.wake_dependents(h.id);`（该分支原先只置 `Cancelled` 终态）⇒ 等它的 `AWAIT` 等待者必须由这里唤醒，否则永远等不到结果（停泊那一支走 `cancel_suspended_task`，内部已 `wake_dependents`）。**契约**：同上文件（`the_force_cleanup_wakes_the_dependent_of_a_non_parked_child` + 停泊支对照组）。**负向验证**：撤掉那一行 ⇒ **该条必红**（等待者仍停在 `AwaitingChild`、未重新入队），停泊支对照组保持绿；注释写明该分支当前因两轮排干而**不可达**，本行是防御性的。
- **SR-042**｜调度热路径深拷贝与线性扫：`begin_run` 每次 `task.body.clone()`（**深拷整棵 AST**，与 `builtin_spawn` 注释「仅复制 Box 指针」不符）、每步 clone 整段 AST、`enqueue` 线性查重、`wake_dependents`/`wake_due_sleepers`/`expire_deadlines` 全表扫 —— `runtime.rs:700-701`、`lib.rs:11539-11552`、`runtime.rs:662-666`、`:756-768`、`:1548-1592`。修：body/segments 改 `Rc<Expr>` 共享；查重配 HashSet；到期扫描用最小堆。
- **SR-043**｜规范镜像内部矛盾：附录 H.6 末段实现注称「参考实现当前**不**唤醒停泊在已关闭通道上的发送方」，与 §17.2.3 实现注、X-01 登记、代码现状（`channel.rs:242-255` 均已唤醒）冲突 —— `docs/wlwl-spec-reference.md:3155-3157`。属**规范载体订正**（同步规范仓源册），非实现改动。

### A5 OOP/模块/类型检查

- **SR-044**｜`wlwl check` 并发契约分析的命名函数展开是指数路径 —— `wlwl-types/src/check.rs:1432-1436`、`:1504-1518`。`f1(){f2();f2()}…f29(){f30();f30()}` 的 30 层无环链即 2^29 次体走查；LSP 同受害。修：按 `(函数名, depth)` 记忆化或给展开预算（超限降级为 notice）。
  - ✅ **已修 2026-12-07（纯记忆化，零语言公共面变更）**：命名函数体走查次数从 **2ⁿ−1** 降到 **n**（修复前实测 n=10/15/20/22/24 五点 = 1023 / 32767 / 1048575 / 4194303 / 16777215；修复后实测 n=10/20/30 = 10 / 20 / 30）。
    - ⚠ **三处订正**：① **坐标**实为 `expand_fn` @ `check.rs:1507-1521`（调用点 `:1435-1438`），本报告原记 `:1432-1436` / `:1504-1518` 差约 3 行；② **数字**：30 层链的**整链**总走查数是 **2³⁰−1 = 1,073,741,823**，本报告原记的 2²⁹ = 536,870,912 是**最深那个函数单独**的次数（`f_k` 被走查 2^(k−1) 次）；③ **建议修法订正**：只按 `(函数名, depth)` 记忆化**不健全** —— 实测证明：去掉 `task_frame` 维度后，规则 ②（共享可变绑定）的通知**静默消失**（假阴性）⇒ 实际用 **5 维键** `(name, depth, in_bubble, fn_stack, task_frame)`：`fn_stack` 因递归守卫按**名字成员**判定（栈不同 ⇒ 守卫结论不同 ⇒ 跳过会漏报），`task_frame` 因规则 ② 按**任务实例**逐个记账。
    - **未取**「展开预算 + 超限降级为 notice」那条路（notice 措辞需业主定）⇒ 走纯记忆化 ⇒ **零 E/W 码、零诊断文本变更、语言公共面零变更**。
    - **新增 Rust 级测量面**（**非**语言公共面、不进任何码表）：`wlwl_types::{concurrency_work_counters, reset_concurrency_work_counters, ConcurrencyWorkCounters}` —— **线程局部**，照 `wlwl_value::ValueWorkCounters` 的既有先例；计数点收在**函数体走查**处（结构内部，不是调用点）。
    - **契约**：`impl/crates/wlwl-types/tests/sr044_expand_cost.rs`（**5 例** = 2 条计数守卫 + 3 条行为守卫）。**负向验证**：① 关掉记忆化 ⇒ 计数守卫红（`count(10)=1023, count(20)=1048575`），同一状态下 3 条**行为**守卫仍绿 ⇒ 记忆化只改「算了几次」、不改「算出什么」；② 去掉 `task_frame` 维度 ⇒ 规则 ② 守卫红（通知消失）。复原后 5 绿。
    - **门禁**：`cargo test --locked -p wlwl-types` **146 单测 + 5 守卫 / 0 failed**（我独立复跑：5 passed，读数 10/20/30）；`cargo check --locked -p wlwl-cli` clean —— CLI 与 LSP **两条路径共用同一入口**（`wlwl-cli/src/main.rs:1873` + `lsp.rs:192` ⇒ `collect_static_diagnostics`），故两处同时受益。
  - ⚠ **残余（登记）**：记忆化约束的是**重复**工作，约束不了**互不相同**的调用路径 ⇒ 指数多条**不同路径**的 DAG 仍是指数成本（每条路径一个不同键）。彻底封顶要走「展开预算 + 降级 notice」那条路（措辞待业主定）⇒ 登记为待办。
  - ⚠ n=30 的「修复前」读数是**定律值**（2³⁰−1）而非直测值：release 下跑了约 30 分钟仍在算（≈1.07×10⁹ 次展开 × 每次克隆 30 元素 `Vec<String>`）⇒ 定律已在 n=10/15/20/22/24 五点实测验证。
- **SR-045**｜重复 `init` 键在 NEW 与方法/属性查找两条路径生效的是不同成员 —— `lib.rs:4201-4211`（`entry.init` 取后者）vs `:3964-3971`（CALL_METHOD 线性 find 命中前者）。修：构造 ClassEntry 时折叠同名（与 §3.2 重绑定语义一致）。
  - ✅ **已修 2026-12-08（主控亲手做）**：`builtin_class` 构造 `ClassEntry` 时**折叠同名成员**（后者覆盖前者，依据 §3.2 重绑定语义 + §13.2「重复 `init` 由后者覆盖」）。此前**每条**成员都 push 进 `members` ⇒ 同名成员**两份都在** ⇒ `CALL_METHOD`/`GET_PROP` 的线性 `find` 命中**前者**，而 `NEW` 用 `init` 变量（**后者**）⇒ 同一条目在两条路径生效的是**不同成员**。
  - **可观察变化**：`CLASS` 里的同名成员现在**只保留后者**（此前 `NEW` 与 `CALL_METHOD`/`GET_PROP` 各取一个）。
  - **契约**：`impl/crates/wlwl-eval/tests/sr045_duplicate_member_contract.rs`（**6 例**，判别性那条的读数由 `1` 变 `2`）。**负向验证**：折叠改回「每条都 push」⇒ **2 条必红** ⇒ 复原后 6/0。
- **SR-046**｜OOP 内建两处陈旧注释与现行实现/规范相反（THIS token「按实例持久」—— 实际每方法体重置；NEW 元数「E0051」—— 实际 E0050）—— `lib.rs:4406-4429`、`:4053-4054`。回归隐患，改注释即可。
  - ✅ **已修 2026-12-06**：两半都核实为**注释错、实现对**。① `NEW` 元数：实现（`lib.rs:4352-4356`）与测试断言（`lib.rs:27298-27301` / `:27317-27320`）都是 `E0050`，规范 §13.1 亦为 `E0050` ⇒ 改 4 处注释（`builtin_class` 文档、`builtin_new` 文档、9a-2 测试段头、两条元数测试的说明）。② `THIS`：`call_value_with_receiver`（`lib.rs:9036-9042` 进入置 `moved=false`、`:9058-9068` 返回还原）⇒ 消费粒度是**一次方法调用**，与规范 §15.2「同一次方法调用内的再次求值 → `E0032`」一致；原注「按实例持久、每方法体重置留给 9a-5」与实现**相反** ⇒ 重写该段，并订正 3 处 `E0095` 措辞（`E0095`/`E0096` 是 `wlwl-error` 的**保留码**，运行期不发射）。零行为改动。✅ **同族已修（2026-12-06 第二批）**：`wlwl-value/src/lib.rs` 的 `ThisToken` 三处 `E0095` 措辞（`:1001` / `:1028` / `:1054`）订正为 `E0032`。
- **SR-047**｜静态并发分析对空名单 `wlwl:std.*` 导入的镜像与运行期不符 —— `check.rs:1173-1187` vs `eval_import`（空名单不绑定任何名字）。静态层对坏程序报 E0014 误导修法。修：删掉空名单整模块导入分支。
  - ✅ **已修 2026-12-08（两处收口，合并为一条「静态层与运行期同口径」修复）**：**坐标订正** —— `check.rs:1173-1187` 实为字段声明，缺陷代码在 `:1270-1284`（`Expr::Import` 分支）。
    ① **删掉空名单整模块导入分支**（`check.rs:1304`）：原先空名单会把五个宿主挂起点成员全按「本地名 = 成员名」收下 ⇒ 它会**覆盖**已有改名映射（`std_imports` 是同一张表）⇒ 诊断里报的是**另一个**成员名。依据：运行期 `eval_import` 空名单**一条都不绑**；规范 §9.2 + 附录 A.2（`name_array` 可空，但规范里**没有**「整模块导入」这条形态）。
    ② **收紧 `host_suspend_member` 的 `unwrap_or(name)` 兜底**（`check.rs:1722-1729`）：原先静态层按**调用点的拼写**认宿主挂起点成员、**不看有没有导入过** ⇒ 对「本就非法」的程序给出一条**误导性**诊断（运行期实际报 `E0020` 未定义名字，把用户引去修并发，而他真正的错是「没导入」）。依据：语言册 **§10.1**「**命名空间成员**…的名字**必须**经 `IMPORT` 导入」⇒ 改为「查不到 `std_imports` ⇒ 不认这个成员」。
  - **可观察变化（§3.2 申报用）**：`wlwl check` 对「**没有**从 `wlwl:std*` 导入过、却调用了宿主挂起点成员（`TCP_ACCEPT`/`TCP_RECV`/`SLEEP_ASYNC`/`HTTP_REQUEST_ASYNC`/`PROCESS_RUN_ASYNC`）」的程序，诊断集合**变小一条**（少掉那条规则 ① 的 E0014；该诊断**不受** `gradual_typing`/`match_exhaustiveness` 开关门控 ⇒ 两个开关都关时变化同样生效）。**定性 = 纠偏，不是破坏**：这类程序**本就非法**（运行期 `E0020`）；所有**正规导入**的程序诊断集合**逐字不变**（仓内规则 ① 的既有用例全部是正规导入，146 条 lib 用例全绿即为证）。⚠ **一处盲区（知悉项，不修）**：运行期按**原生函数注册的成员名**判定 ⇒ 「经**用户模块**转出**同名**成员」运行期仍抓得住，而静态层不记用户模块的导入 ⇒ 收紧后这一角落静态层不再报（**运行期兜住**）⇒ 为它去扩静态层的导入追踪要引入跨模块解析，成本远大于收益。
  - **契约**：`impl/crates/wlwl-types/tests/sr047_048_types_contract.rs`（**11 例**，含判别性 `an_unimported_host_member_is_not_reported` 与反向守卫 `the_same_call_shape_is_still_reported_when_the_member_was_imported`）。**负向验证**：兜底改回 `unwrap_or(name)` ⇒ **恰好那一条必红**（`got ["SLEEP_ASYNC"]`），其余 **10 条全绿**；复原后 11/0。
- **SR-048**｜`.wll.sig` 条目名解析过宽：`EXPORT` 后不要求分隔空白、名字收 Unicode 字母 —— `wlwl-types/src/sig.rs:184-196`。签名是契约，宽容解析掩盖拼写错误。修：要求边界空白；字符集收窄到标识符文法。
  - ✅ **已修 2026-12-08（部分收紧，Unicode 一项按规范保留）**：`sig.rs:204` 要求 `EXPORT` 后**必须有分隔空白**；`sig.rs:238` 名字**首字符**必须是字母或 `_`（§1.3 `identifier` 文法），其后是字母/数字/`_`；诊断仍走既有 `E0010`（`sig_syntax_error`），**零新增 E/W 码**。⚠ **「Unicode 字母」一项按规范保留不拒**：§1.3 明文「`letter` 含 Unicode 字母类别（含中文）」「非 ASCII 标识符是合法的」⇒ 实现侧拒它会让签名解析拒收**规范合法**模块的 `.wll.sig`（违一致性册 §0.4「必须接受所有一致程序」）⇒ **若业主要 ASCII-only，须先改规范 §1.3 / 附录 E.1**，实现侧才是一行改动（`is_alphabetic()` → `is_ascii_alphabetic()`）。
  - **可观察变化（§3.2 申报用）**：`.wll.sig` 的**接受面收窄**（破坏性）—— `EXPORTFOO : INTEGER` ⇒ `EXPORT FOO : INTEGER`；`EXPORTadd (…)` ⇒ `EXPORT add (…)`；`EXPORT 1FOO : INTEGER` ⇒ `EXPORT FOO : INTEGER`；`EXPORT 123 : INTEGER` ⇒ `EXPORT FOO : INTEGER`；`EXPORT`（后面什么都没有）⇒ `EXPORT FOO : INTEGER`。⚠ **仓内 12 份既有 `.wll.sig` 夹具全部是 `EXPORT <名字>` 形态 ⇒ 无需改动**（已逐一核对）。
  - **契约**：同上文件（SR-048 3 条 + 接受面总账 + 合法形态对照组）。**负向验证**：名字解析改回旧形态 ⇒ **3 条必红**（无空白不拒 / 首字符数字不拒 / 接受面总账不成立），合法签名与 Unicode 标识符两条保持绿。

### A6 标准库核心面

- **SR-049**｜`WRITE_BYTES` 段注释档位漂移：写「16 MiB」，实际与规范 §2.2 都是 1 MiB —— `fs.rs:1218-1219` vs `:1135`。改回注释。
  - ✅ **已修 2026-12-06**：两处注释（`fs.rs:1154` 与 `:1213-1219`）改回 **1 MiB** —— `MAX_READ_BYTES = 1024*1024`（`fs.rs:1135`），规范 §2.2 同为 1 MiB（`WRITE_BYTES` = 64 MiB = `compress::MAX_DECOMPRESSED`）。⚠ 原注还多写了一句「档位从 1 MiB 推到了 16 MiB」—— 那是**从未发生**的事，一并删除。零行为改动。
- **SR-050**｜fs.rs SPEC 三段「附录 A 抄件尚未同步 ⇒ 守卫会红」的断言已过期（v1.0.4 已落表、守卫全绿）—— `fs.rs:120-138`。改写为指向 D-21（与 lib.rs D11-019 的「指针过期」教训同款）。
  - ✅ **已修 2026-12-06**：三段改写为指向 **D-21**（v1.0.4 公共面扩充 58 员 ⇒ 附录 A 抄件已同步；`check-appendix-a` / `stdlib_appendix_a_sync` 在 CI 全绿，本机未检出规范仓时后者按设计 panic、**无回落**）。✅ **同族已修（2026-12-06 第二批）**：`wlwl-std/src/text.rs:72-75`（`NFKC` / `CASE_FOLD` / `STRIP_INVISIBLE` 三员）同款过期断言一并改写为指向 D-21。
- **SR-051**｜`WALK_DIR` / `MOVE` 跨设备回退的目录递归无深度闸 —— `fs.rs:720-832`、`:1033-1080`。`\\?\` 长路径下可构造万层嵌套 ⇒ 栈溢出 abort。**疑似**（需长路径前缀构造）。修：显式深度上限或迭代化；至少 §2 成文深度边界。
- **SR-052**｜`PRINT` / `PRINT_ERR` 用 `println!`/`eprintln!`，stdout 写失败（管道关闭）会以 Rust panic 终止 —— `io.rs:49`、`:61`。**疑似**（行为依赖宿主环境）。修：改 `write!` + 显式失败策略并成文。
  - ✅ **已修 2026-12-08（波 4）**：改**显式 `write!`** + **成文的失败策略**（写失败不再以 Rust panic 终止进程）；条目原标「疑似」⇒ 修复前先**复现**（关 stdout / 接断管道），复现成功后才改。**契约**：`impl/crates/wlwl-std/tests/sr052_054_058_std_contract.rs`。**负向验证**：还原 `println!` 形态 ⇒ 子进程 panic（`failed printing to stdout: 管道正在被关闭。 (os error 232)`）⇒ 必红。

### A7 文本/安全面

- **SR-053**｜regex `PRIO_MAX=64` 截断后，leftmost-first 裁决键在 ≥65 层分支嵌套模式上塌缩，可能选错分支 —— `regex.rs:980`、`:1279-1302`、`:1070-1073`。**疑似**（静态推导完整，缺一条 ≥64 层嵌套交替的运行时用例定案）。修：prio 满后改双键裁决，或 PRIO_MAX 与 MAX_NEST(256) 联动；补契约。
  - ✅ **已修 2026-12-07（定案 → 修）**：① **定案**：补 ≥64 层嵌套交替 + 平铺交替两条用例，实测**断崖精确落在 `PRIO_MAX = 64`**（深 63 取 `P`、深 64 取 `PQ`；平铺 63 支 `P`、64 支 `PQ`），`RE_SEARCH` / `RE_FIND_ALL` 两条路径症状相同 ⇒ 疑似**转实**。期望值取自 **Python `re`**（独立第二实现，leftmost-first 同族），非抄本实现输出。② **规范侧有明文**（标准库册 §16.2「左最早,不是左最长」，`docs/wlwl-spec-reference.md:6024`；§16.5 括号嵌套上限 256 ⇒ 65 层嵌套是**合法模式**）⇒ 走「**修**」分支。③ **修法**：`PRIO_MAX` **64 → 256**（与编译期 `MAX_NEST` **同源**的推导：嵌套交替链深 d ⇒ 占 d+1 层括号 ⇒ d ≤ 255 ⇒ 判别位永远落在封顶内）+ 连带 `prio_len` **`u8` → `u16`**（满路径 256 会**回绕**）+ 订正 4 处失效注释。⚠ **未选「双键裁决」**：第二键必须**忠实保序**，有界摘要（路径长度 / 末次分裂 pc / 溢出见证）都不是保序的（各有反例）；唯一保序的第二键是完整路径 ⇒ 贪婪热路径退回 O(n²)（正是 `PRIO_MAX` 当初为 W-04 基准而设的原因）⇒ 双键裁决属 VM 结构性改造，须单独立项。④ **契约**：`impl/crates/wlwl-eval/tests/regex_prio_contract.rs`（**12 例**：嵌套族 / 平铺族 / 封顶与编译期闸同源的边界）。**负向验证**：`PRIO_MAX` 改回 64 ⇒ 3 条必红（`got PQ`），复原 ⇒ 12 绿。⑤ **读数**：独立复跑 12 passed / 0 failed；`cargo test -p wlwl-std` 396 passed；相关契约 19+14+18+13 passed。
  - ⚠ **残余（本条不修，待裁决）**：**平铺交替 ≥257 支**仍会塌缩（路径长度 = 支序，封顶管不到）⇒ 彻底修需**无界路径**或**平衡交替树**（把路径压成 log₂ 支数）—— VM 结构性改造，**单独立项**。⚠ **未把它钉成契约**（钉死等于把 bug 写成契约）。
  - ⚠ **基准存档同步**：`impl/crates/wlwl-eval/benches/baseline.txt` 段九原记「路径长度封顶 64」与**已被证伪**的推理（「交替的选择深度是模式里的分支数…64 绰绰有余」）⇒ 已订正，并标明该段读数**测于 `PRIO_MAX = 64` 下、待重测**（封顶改 256 ⇒ `Thread` 内联数组 64 → 256 字节、每次分叉拷贝量 ×4；线性结论不受影响，常数因子变了）。
- **SR-054**｜`RE_SEARCH`/`RE_FIND_ALL`/`RE_REPLACE`/`RE_SPLIT` 对主串做两次 `Vec<char>` 收集 —— `regex.rs:2146-2303` 与 `:1641/1654`。修：`find`/`find_all` 改收 `&[char]`。
  - ✅ **已修 2026-12-08（波 4）**：主串**只物化一次**（`find`/`find_all` 改收 `&[char]`，五个 `RE_*` 调用点一并改）+ **确定性工作量计数器** + **结构守卫**（防缺陷形态悄悄回来）。**契约**：`impl/crates/wlwl-std/tests/sr052_054_058_std_contract.rs`。**负向验证**：还原成两次收集 ⇒ 计数读数 `got 2` ⇒ 必红。

### A8 系统面/扩展/CLI

- **SR-055**｜扩展命名空间内重复成员名静默覆盖 —— `wlwl-ext/src/registry.rs:158-197`。命名空间重名报错、成员重名沉默，行为不对等。修：`insert` 返回 `Some` 时报契约错误。
  - ✅ **已修 2026-12-08（波 4）**：扩展命名空间内**重复成员名不再静默覆盖** ⇒ `insert` 返回 `Some` 时报**契约错误**（既有码，零新增）。**契约**：`impl/crates/wlwl-ext/tests/sr055_ext_contract.rs`（3 例；测试期用 `rustc --crate-type cdylib` 编一份真扩展并加载）。**负向验证**：还原成静默覆盖 ⇒ 必红。
- **SR-056**｜LSP `read_frame` 按 `Content-Length` 无上限分配 —— `cli/src/lsp.rs:791-812`。畸形帧声明巨量长度 ⇒ abort 杀死 LSP。修：设帧上限（如 16 MiB）；`read_line` 限长。
  - ✅ **已修 2026-12-07（裁决：修；由主控亲手实现 —— 原派工 agent 撞 Token Plan 上限死在调研阶段）**：**三处无上限读取**全部收口 —— ① 帧载荷长度：`Content-Length` **先**与 `MAX_FRAME_BYTES`（**16 MiB**）比，超限**在分配之前**就返回违例（分配完再报错，那正是 abort 的成因）；② 帧头行：`read_line` 对行长无上限 ⇒ 改 `read_line_bounded`（逐字节读 + `MAX_HEADER_LINE_BYTES` = 8 KiB 上限）；③ 载荷不是合法 UTF-8 ⇒ 此前**静默**当作 EOF 收工 ⇒ 现在同样是**可见**的违例。
  - **违例的行为链**（逐字）：`read_frame` 返回 `FrameRead::Violation(reason)` ⇒ `Server::run()` 走 LSP **既有的** `window/logMessage` 通道（`type: 1` = Error）把原因报出去 ⇒ **终止这条连接** ⇒ 退出码 **3**（语言核心册 §11.4「读不出来的文本」）。⚠ **不 abort**（allocator abort / panic / 信号死都没有）⇒ §11「失败可见」成立：**进程死掉诊断就丢了**。⚠ **零新增 E/W 诊断码**：`window/logMessage` 是 LSP 的**传输层**通道，不是语言诊断 ⇒ 不进码表。
  - **契约**：`impl/crates/wlwl-cli/tests/lsp_frame_limit_contract.rs`（**3 例**）：① 超大 `Content-Length`（声明 1 TiB）⇒ 退出码 3 + 有 `window/logMessage` 且文案点名「超过帧上限」；② 超长帧头行 ⇒ 退出码 3 + 文案点名「帧头行」；③ **合法帧不误伤**（`initialize` 仍正常服务、退出码 0）。**负向验证**：把违规路径改回「静默退出」的旧行为 ⇒ **2 例必红**（`expected exit 3, got 0`），「合法帧仍被服务」那条保持绿 ⇒ 守卫不是死测试；复原后 3 绿。
  - **门禁**：契约 **3 passed / 0 failed**（我独立复跑两次：修测试助手前一次因助手自身 bug 误红、修正后绿）；另加 `lsp.rs` 内联单测 4 例（正常帧 / 超限长度 / 超长头行 / 三种畸形头 ⇒ 可见违例）。
- **SR-057**｜LSP 在未 `shutdown` 时收到 `exit` 也返回成功退出码（LSP 规范要求非零）—— `cli/src/lsp.rs:127-134`、`:88-90`。
  - ✅ **已修 2026-12-08（波 4）**：未 `shutdown` 就 `exit` ⇒ 退出码**非零**（依 LSP 规范）。⚠ **连带订正了既有测试** `impl/crates/wlwl-cli/tests/lsp_smoke.rs` —— 它原来**断言了缺陷行为**（退出码 0）⇒ 必须改，否则门禁红。**契约**：`impl/crates/wlwl-cli/tests/sr057_lsp_exit_contract.rs`。**负向验证**：还原成退出码 0 ⇒ 必红。
- **SR-058**｜`PROCESS_RUN` 超时路径的 `taskkill` 经 PATH/CWD 解析 —— `process.rs:230-237`（机制本身是 §19.3 钦定，合规；仅解析面）。修：`%SystemRoot%\System32\taskkill.exe` 全限定。
  - ✅ **已修 2026-12-08（波 4）**：`taskkill` 改 `%SystemRoot%\System32\taskkill.exe` **全限定**（不走 PATH / CWD）；取不到 `SystemRoot` ⇒ 跳过 `taskkill`、只走 `child.kill()`（那道底线**无条件**执行）。**契约**：`impl/crates/wlwl-std/tests/sr052_054_058_std_contract.rs`（断言交给操作系统的那个程序路径 ⇒ 裸 `taskkill` 必红）。**负向验证**：还原成裸 `taskkill` ⇒ 必红。
- **SR-059**｜扩展成员无载荷时的 `ERR` 载荷是字符串而非字典（std 全域 `{kind, op, reason}` 形状的孤例）—— `registry.rs:282-290`。修：统一为 `ERR([kind: "ExtensionError", …])`。
  - ✅ **已修 2026-12-07（裁决为「修」；owner 授权代理裁决）**：宿主自造的扩展 `ERR` 载荷**从字符串变字典** —— `impl/crates/wlwl-ext/src/registry.rs:304-307`（无载荷分支）⇒ `ext_err(qualified, reason)`；`:339-342`（rc≠0 且无 `err` 载荷）**同形**；`:398` 改走 `Value::dict(...)`（ADR-0035 S2 的公共构造入口，与 std 各 `*_err` helper 逐字同款）。
    - **形状照抄 std 全域**（`std.fs` 的 `fs_err` @ `fs.rs:270-279`、以及 `net.rs:271` / `log.rs:352` / `process.rs:316` / `compress.rs:108` / `kernels.rs:146`）：三个键 `kind` / `op` / `reason`，值**全是字符串**。**零新增 E/W 码**、**不留兼容开关**。
    - ⚠ **两处口径（owner 授权代理裁决，2026-12-07 拍板）**：① `kind` 由 snake_case 的 `"extension_error"` 统一为 **`"ExtensionError"`**（std 全域**无一处** snake_case，且与扩展自己的 `TlsError`/`CryptoError` 同族同款）；② `op` 取**限定名** `"<ns>:<member>"`（std 因命名空间固定可用裸名；扩展命名空间是**运行期**加载、不进公共面 ⇒ 裸成员名不唯一，限定名正是 ABI 规定的**运行期派发键**）。**字段名与形状**与 std 逐字一致，**`op` 的取值**按扩展域实际情况取限定名。
    - **覆盖面核实**：`registry.rs` 里返回 `ERR` 的分支共 **3 处** —— ① `:304` 无载荷（宿主自造）✅ ② `:339` rc≠0 无 `err`（宿主自造）✅ ③ `:330` 扩展自带 `{"err": {...}}` ⇒ **原样透传**（`kind` 是扩展自己的家族名，宿主不改写）—— 契约用例 `t3` 反向钉住这条。
    - **契约**：`impl/crates/wlwl-ext/tests/sr059_extension_err_payload_contract.rs`（**4 例**；做法：测试运行时用 `rustc --crate-type cdylib` 编一份最小扩展并**真的加载**它 —— 载荷形状只在动态库边界上才观察得到）。**负向验证（两段独立回退）**：① 回退载荷形状（改回 `Value::String`）⇒ **2 红 / 2 绿**；② 回退 `kind` 值 ⇒ **1 红 / 3 绿**；两次均已复原（复原后文件哈希与修复版逐字相同）。
    - **门禁**：`cargo test --locked -p wlwl-ext` **5 单测 + 4 契约 / 0 failed**；受影响面既有消费者 `cargo test -p wlwl-eval --test ext_loader_contract` **22 passed / 0 failed**；clippy `-D warnings` exit 0；我**独立复跑**契约 **4 passed / 0 failed**。
    - ⚠ **跨仓/邻仓遗留（不在本轮授权内，未动）**：`impl/ext/wlwl-tls-ext/tests/common/mod.rs:222` 有一份**镜像宿主旧行为**的 fixture（`"kind": "extension_error"`）—— 该 crate 是**独立 workspace**、且它是扩展**自带**载荷的测试替身、不经宿主 `interpret` ⇒ **不受本次改动影响、不会变红**，但它与宿主口径已分叉，需另行同步；规范仓 `wlwl-spec-v1` 若已明文扩展 `ERR` 载荷形状，亦需同步订正。

- **SR-060**｜【**2026-12-07 新发现**】附录 G 生成器的默认输出路径**依赖 CWD** ⇒ 在别的目录运行会**静默写出散落副本**、而仓根那份**不刷新** —— `wlwl-eval/src/bin/gen_appendix_g.rs:21-22`（默认 `PathBuf::from("../docs/appendix_G.md")`，注释写「假设从 `impl/` 运行」）。**实测证据**：本机直接跑该二进制（工作目录 = 包根 `impl/crates/wlwl-eval`）⇒ 写出 `impl/crates/docs/appendix_G.md`，与仓根 `docs/appendix_G.md` **逐字节相同**（SHA256 一致）⇒ 说明「改注册表 → 重跑生成器 → 跑 lock test」这条流程**只要换个目录运行，就一直在对着过期副本工作**，而 lock test 比的是仓根那份 ⇒ **静默失效**。（注：`cargo test --all-targets` **不会**执行 bin 的 `main` ⇒ 门禁本身不污染工作树；本条的触发面是「手工运行生成器时的工作目录」。）修：默认路径改用 `CARGO_MANIFEST_DIR` 推导的**仓根绝对路径**（或强制显式传参并拒绝相对路径）。
  - ✅ **已修 2026-12-07**：`default_target()` 改由 `CARGO_MANIFEST_DIR` 上溯三级到仓根（绝对路径）；新增 bin 内守卫 `default_target_is_the_repo_root_appendix_g`（断言**绝对路径** + 文件名 + 父目录名 + **不在 `impl/` 内部**）。负向验证：改回相对路径 ⇒ 该守卫必红。

---

## 7 规范符合性总矩阵

| 章节 | 结论 | 涉及发现 |
|---|---|---|
| 语言册 §1 词法 | ✅ 主体一致；2 处偏差（裸 CR、行号计数） | SR-005、SR-027 |
| §2 类型与值 | ✅ 主体一致；`==` 对 ERR 的**值形状**偏差（令牌已对）；NaN 口径未成文 | SR-013、SR-029 |
| §3 变量/作用域/单元格 | ❌ **P0**：闭包调用升级可变性 ⇒ E0024 失效 | **SR-001** |
| §4 表达式 | ⚠ 累加器快路径类型放宽；CONCAT/INDEX 口径未登记 | SR-008、SR-032 |
| §5 函数 | ⚠ strict_types 缺 INTEGER→FLOAT 放宽 | SR-010 |
| §6 控制流 | ✅ 主体一致 | — |
| §7 模式匹配 | ⚠ 字面量模式同型相等；字节串模式缺 | SR-012、SR-026 |
| §8 错误模型 | ✅ 码表零新增零缺失、丢弃点矩阵 8 格齐备、§8.2 透明传播成立；⚠ 控制流族丢令牌、`==` 值形状、PANIC 校验、模块顶层 Return | SR-011、SR-013、SR-035、SR-037 |
| §9 模块系统 | ✅ E0021/E0040/E0041 口径齐备；⚠ 空名单镜像不符、顶层 Return | SR-047、SR-035 |
| §11 诊断 | ✅ schema 五元组、多诊断通道、退出码表逐条一致；`<runtime>:0:0` 退化已收敛且无残留可达路径；span ④ 在案待办与登记一致 | — |
| §13–§15 OOP/行为类型/THIS | ✅ 协议状态机、七类逃逸边界、线性消费、SET_PROP 校验序逐条落地；⚠ 边缘（重复 init、注释陈旧、sig 解析宽） | SR-045、SR-046、SR-048 |
| §16 OOP×并发 | ✅ 合规 | — |
| §17 并发 | ⚠ 六项重点修复全落地（X-01/02/23/24、B-1、B-2）；**P0**：TRY_* 搁浅；⚠ 取消扫描缺、死锁检测盲区、AWAIT 过早放弃 | **SR-003**、SR-014、SR-015、SR-016 |
| §18 复杂度 | ✅ X-04/X-12/X-15/X-25 收敛落地；❌ UNIQ 平方级（未登记） | **SR-018** |
| §19 内存与资源 | ⚠ 热路径深拷贝、Rc 环、REPEAT abort | SR-031、SR-033、SR-034 |
| 附录 A / G | ✅ 三方对拍逐成员一致（沿用收口批实测）；OOP 六条一致 | — |
| 附录 H | ✅ 主体一致；⚠ 镜像 H.6 实现注自相矛盾 | SR-043 |
| 标准库 §1–§8 | ✅ X-05/X-09/X-20/X-27/X-28/X-29/X-31 全落地、fs 26 员/句柄 RAII/json 深度闸合规；⚠ FORMAT 键序分叉未登记、UNIQ、注释漂移 | SR-017、SR-018、SR-049、SR-050 |
| 标准库 §11–§13、§16、§22 | ✅ sanitize 幂等/mXSS 防线/实体全表、regex 线性时间（Thompson+Pike VM 无回溯）、encode 常数时间比较与 KDF 参数界、text 全对拍；⚠ SANITIZE_SCRIPT 字典键、regex PRIO 截断 | SR-019、SR-053 |
| 标准库 §9/§10/§15/§17–§21/§23–§26 | ✅ B-2/B-6/W-36 落地、假时钟气泡、rand 播种、compress 炸弹护栏、process 不经 shell、sync/log/signal 全表对拍；⚠ 扩展 FFI/DLL 搜索面/LSP/成员重名 | SR-020、SR-021、SR-055–SR-059 |

---

## 8 性能优化机会汇总（非规范性，均为 P2）

按预期收益排序：

1. **SR-033**（变量读深拷贝 + 调用帧克隆）：`Array`/`String` 改 `Rc` 共享 + 写时复制 —— 字典已经这么做了（X-04 的哈希索引 + 插入序物化），数组/字符串未跟进。对「循环里读大数组」类程序是数量级收益。
2. **SR-042**（调度热路径）：任务体 `Rc<Expr>` 共享（每次任务跑/切段 clone 整棵 AST 是并发程序最大常数）；`enqueue` 查重与三个全表扫改集合/堆。
3. **SR-044**（check 展开指数路径）：记忆化 —— 当前是唯一可能「真挂死」的性能项。
4. **SR-024**（stable_tree O(n²)）：自底向上哈希。
5. **SR-022 / SR-054 / SR-031**：解析热路径分配、正则双次收集、REPEAT 超大分配 —— 小改动。
6. 既有基准存档（`benches/baseline.txt` 14 段）纪律不变：任何优化沿用「确定性工作量计数 + 负向验证」体例，不用墙钟比值（D13-092）。

## 9 健壮性加固清单（P2 中与「失败可见性」相关者）

- 失败**不可见**类：SR-031（REPEAT abort）、SR-051（目录递归栈溢出）、SR-056（LSP 巨量分配 abort）、SR-006（解析栈溢出）—— 四条都是「进程死、无诊断」，与 §11 的失败可见纪律相悖；统一走「标定上限 + 既有诊断码」。
- panic 类：SR-002（已列 P0）、SR-052（println! 管道 panic）。
- 搁浅/丢失类：SR-003（已列 P0）、SR-039（取消残留登记）、SR-040（取消不继承）。

---

## 10 防误报边界与「应登记而未登记」清单

- **X-01…X-31 全表核对结论**：31 条登记的收敛代码全部在位（X-04 哈希索引、X-12 快路径、X-13 累加器侧、X-15 相等走索引、X-25 CellStr、X-26 重复键折叠、X-27 SUB 越界、X-28 零方差、X-29 PATH_JOIN 保留根、X-30 字节串 `${}`、X-31 OK(x)……逐条见各路「已核实合规要点」）。
- **在案待办核对**：E0103 span ④（函数体作用域结束按调用点报告）与登记一致，不计缺陷；v0.12.0 P0③（宿主挂起点 E0014）已闭合（D-22/W-10）；P0④（span 退化）已收敛（R-3/F1 落地）。
- **本轮新挖出的「实现与规范不一致、且未按一致性册 §5.4 体例登记」的差异**（按 §5.2 第 3 条，这些**必须**走登记或收敛，不能悬置）：
  1. **SR-018**（UNIQ 平方级 vs §5.3 硬条款）—— 优先级最高，因为它挂在**规范性**复杂度条款下。
  2. **SR-017**（成员 FORMAT 键序与全局内建分叉）—— §4 明文「同一个函数」。
  3. **SR-013**（`==`/`!=` 的 ERR 值形状）—— §2.4 两处明文。
  4. **SR-032**（CONCAT 字符串臂 / INDEX 字节坐标）—— 是否属「保留的兼容行为」需裁决后登记。
  5. **SR-037**（PANIC 实参不校验）与 **SR-035**（模块顶层吞 Return）—— 需一次口径裁决再定「修」或「登记」。
  6. **SR-025**（尾逗号接受面）与 **SR-026**（字节串模式）—— 接受面超出附录 A.2，按 §0.4 口径属「过松」，登记为宽容扩展或收紧。
- **登记读数的轻微漂移（非行为缺陷）**：X-03 登记写「契约测试 27 例」，`e0103_contract.rs` 现为 26 个 case —— 建议随下一轮登记更新顺手订正。

---

## 11 处置建议（三批；实际进度见 §11.0）

> v0.12.1 已正式发版 ⇒ 本报告的发现**不构成对已发版的追改**；按仓库体例进下一轮（v0.12.2 或补丁轮次）。tag 不打（留给发版）。

### 11.0 进度总表（2026-12-06 回填）

> **口径**：**行为项** = 改了可观察行为；**注释/文案项** = 零行为改动。下面的三批原始切分（§11.1 起）是**建议**，本表记的是**实际进度**。
> **门禁**：本地 HEAD `255a92f`（**未推**；`origin/main` 仍停在 `b78967a`）· `cargo fmt --all -- --check` **0 diff** · `cargo clippy --locked --workspace --all-targets -- -D warnings` **0 error**。⚠ **全量测试在本机拿不到完整读数**（两次分别在 2400s / 3600s 上限被终止；已跑过的 target 全部 `0 failed`，唯一失败是 `wlwl-error --lib` 的 5 条**环境性**失败）⇒ **push 后的 CI 三平台是首个完整全量检查**。逐 target 实测基线与成因见 **§11.2**。
> ✅ **验证等级补记（2026-12-07）**：P0 三条与 11-29/11-30 那批的**专属契约已于今天补跑全绿** —— eval 侧 11 个契约目标（18 / 16 / 19 / 14 / 15 / 38 / 22 / 14 / 24 / 13 / 18 例，全部 0 failed）+ `lexer_crlf_and_span_contract` 17 例 + `formatter_tests` 41 例 ⇒ 那批的读数已从「CHANGELOG 记录值」**升级为「本机实测」**。⚠ **至今仍未验证的只剩一处：CI 全量**（#352 起连续 12 次全红；`cargo-deny` 那一步 0～1 秒早退、本机不可复现；它之后还有 10 道门禁**一次没跑过** ⇒ 审计批从未拿到完整 CI 读数，见 §11.3.1）。

| 批次 | 项 | 状态 |
|---|---|---|
| 批次一 | P0 × 3（SR-001 / SR-002 / SR-003） | ✅ **全清**（2026-11-29 / 11-30） |
| 批次一 | P1 行为项 × 12（SR-004 / 005 / 007 / 008 / 009 / 010 / 011 / 012 / 017 / 019 / 020 / 021） | ✅ **全清**（2026-11-30） |
| 批次一 | 注释/文案 × 5（SR-036 / 038 / 046 / 049 / 050） | ✅ **全清**（2026-12-06，零行为改动） |
| 批次一 | SR-059 | ✅ **已修**（2026-12-07：扩展 `ERR` 载荷统一为 `{kind, op, reason}` 字典） |
| 批次二 | SR-017 | ✅ 已修（2026-11-30，**直接修**而非登记） |
| 批次二 | SR-013 | ❌ 核实**不属实**（2026-11-30，实现不改） |
| 批次二 | SR-025 + SR-026 | ✅ **已修**（2026-12-07：尾逗号收紧报既有 `E0012` / 字节串可作模式） |
| 批次二 | SR-032 / SR-035 + SR-037 | ✅ **已修**（2026-12-07：CONCAT/INDEX 收敛到规范口径 · 模块顶层 Return 镜像程序顶层 · PANIC 实参校验） |
| 批次二 | SR-018 | 📌 **登记待办**（§11.1 裁决：需给 `Value` 定哈希语义 + 规范侧订正 ⇒ 本轮不实现） |
| 批次三 | SR-014 / 015 / 016（并发三条）+ 2 条核实新发现 | ✅ **已修**（2026-11-30 / 12-01） |
| 批次三 | SR-044（check 指数展开）/ SR-053（regex PRIO 塌缩）/ SR-024（stable_tree O(n²)）/ SR-056（LSP 帧上限） | ✅ **已修**（2026-12-07：纯记忆化 / 定案后修 / 自底向上复用 / 帧上限收口） |
| 批次三 | SR-006 / SR-033 / SR-042 / SR-051 / 规范侧 SR-043 | ⬜ **未开工**（SR-006 需新诊断码 + 规范条款；SR-033/042 需 ADR） |
| P2 | SR-027 | ✅ 已修（2026-11-30，记作 SR-007b；本次回填） |
| P2 | SR-060（**2026-12-07 新发现**，总数 59 → 60） | ✅ 已修（生成器默认路径不再依赖 CWD） |
| P2 | **2026-12-08 批量落地 12 条**：SR-030 / 039 / 040 / 041 / 045 / 047 / 048 / 052 / 054 / 055 / 057 / 058 | ✅ **已修**（四路并行 + 主控亲手两条；全部零新增码、全部带契约 + 负向验证；含 6 条**破坏性变更**，见 `CHANGELOG.md` §十八 的申报） |
| P2 | **2026-12-08 第二批落地 4 条**：SR-022 / 023 / 028 / 031 | ✅ **已修**（主控亲手做 —— 派工的两个 agent 撞 Token Plan 上限死在调研阶段、**零代码改动**，见 §11.5；全部零新增码、全部带契约 + 负向验证；含 **1 条破坏性**（SR-031 超限报错）+ **1 条公共面输出变更**（SR-028 `TypeExpr::display()` 改方括号 ⇒ 翻转 `api_surface.rs` 四条断言），见 `CHANGELOG.md` §十九 的申报） |
| P2 | 其余 6 条 | ⬜ 未开工（SR-029 需 NaN 口径裁决 · SR-033/034/042 属 ADR-0036 · SR-043 跨仓 · SR-051 需规范窗口） |

**合计**：P0 **3/3** · P1 **15 已修 + 1 不属实 + 2 待裁决**（= 18）· P2 **33 已修 / 6 未开工**（= 39，含新增的 SR-060）⇒ **全盘 60 条里已修 51 条（85%）**；剩余 6 条 P2 = SR-029 / 033 / 034 / 042 / 043 / 051（其中 **SR-033/034/042 属 ADR-0036**、**SR-043 跨仓**、**SR-051 需规范窗口**、**SR-029 需 NaN 口径裁决**）。

⚠ **本表取代**原文「三批均需业主裁决后动工」的状态口径：批次一与批次三的并发三条**已经动工并收口**（仓内未见单独的裁决记录文件；进度以本表与 `CHANGELOG.md` 的 `[Unreleased]` 段为准）。

### 11.1 裁决台账（2026-12-07 · 业主授权代理裁决）

> **授权**：业主 2026-12-07 指示「尚待我裁决的项目请在请示顾问的前提下，自行选择最优解，然后修订相关文档，最后 push」。
> **顾问已请示**：本次裁决经顾问模型复核，采纳其两条硬约束 —— ① **不得重新拍板已在案的两条**（`CHANGELOG.md` §八之四 已把 **SR-006 / SR-018** 记为「本轮不修 + 登记」⇒ 本台账沿用该立场，只补登记形式）；② **push 授权只覆盖本仓 `main`**（规范仓 `wlwl-spec-v1`、tag、release **不在**本次授权内）。
> **共同底线**：不新增 E/W 诊断码（规范版本锁死 v1.0.4）⇒ 凡需新码的一律**登记待办**；凡改可观察行为的，必须按一致性册 §3.2 **申报破坏性**并补契约；**不留兼容开关**（仓库纪律「消除同一命名空间里的两套语义」）。

| 项 | 裁决 | 处置 | 依据与代价 |
|---|---|---|---|
| **SR-018** UNIQ 平方级 vs §5.3「必须 O(n) 期望」 | **本轮不实现，登记为待办 + 规范侧文本须订正**（沿用 §八之四 已记录的立场） | 台账 + 方案草案 | 实现须给 `Value` 定哈希语义（`NaN≠自身`、`1`=`1.0`、Dict 无序、闭包结构相等）= **规范级语义决策**，会改 `UNIQ` 的可观察输出，且需规范仓发版窗口 |
| **SR-032** `CONCAT(String,String)` 返回码点数组 / `INDEX(String)` 用字节坐标 | **收敛到规范口径（修）**：`CONCAT(String,String)` → `E0030`；`INDEX(String)` → **码点坐标** | 破坏性变更 + 契约 + §3.2 申报 | §18.3 明文 CONCAT 是**两数组连接** ⇒ String 实参属类型错；`INDEX(String)` 与其余字符串下标（全为码点坐标）分叉 ⇒ 同族两套语义 |
| **SR-035** 模块顶层静默吞 `Signal::Return` | **修**：至少报 `E0014`** | 契约 + §3.2 申报 | 同一形态走程序入口报 E0102/E0014，走模块加载却成功 ⇒ 两套语义 |
| **SR-037** `PANIC(msg)` 不校验 `msg` 是 STRING/DICT | **修**：复用**既有 `E0030`**（零新增码） | 契约 | §8.4 明文「必须是」；同族 `ERR(e)` **已有** E0030 校验 ⇒ 复用而非新码 |
| **SR-025** 尾逗号接受面超出附录 A.2 | **收紧**：报**既有 `E0012`**（零新增码） | 破坏性变更 + 契约 + §3.2 申报 | 附录 A.2 是接受面的规范来源；族内口径不一（数组/字典/模式/子句表/导入名表）⇒ 统一收紧 |
| **SR-026** 字节串字面量作模式被拒（E0010） | **修**：折叠 `BytesLit` 进模式臂 | 契约 | 附录 A.2 的 `Literal` **含** `bytes_lit` ⇒ 现状是**实现比附录窄**（不是宽容）⇒ 补齐 |
| **SR-059** 扩展成员无载荷时 `ERR` 载荷是字符串 | **修**：统一为 `ERR([kind: "ExtensionError", op, reason])`** | 破坏性变更 + 契约 + §3.2 申报 | std 全域 `{kind, op, reason}` 形状的**孤例** ⇒ 消除同族两套载荷形状 |
| **SR-006** 解析/词法/格式化无递归深度上限 | **本轮不实现，登记为待办 + 方案草案**（沿用 §八之四 已记录的立场） | 台账 + 草案（照 eval 侧「标定 + 保守取值」流程） | 需**新诊断码 + 规范条款**，而规范版本锁死 v1.0.4 ⇒ 新码须等规范仓发版窗口 |
| **SR-051** fs 目录递归无深度闸 | **本轮不实现，登记为待办** | 台账 + 复现方法（长路径前缀构造） | 条目自身标「疑似」；修法需「§2 成文深度边界」= 跨仓 ⇒ 先复现再定改法 |
| **SR-056** LSP `read_frame` 按 `Content-Length` 无上限分配 | **修**：设帧上限（16 MiB）+ `read_line` 限长；**超限 ⇒ 记诊断并终止该连接**（不 abort 进程） | 契约 | §11「失败可见」纪律：畸形帧不得杀死进程；上限值取 16 MiB 与现有 fs 侧的量级一致 |
| **SR-043** 规范镜像 H.6 实现注与代码现状矛盾 | **本轮不做（跨仓）**：登记 + 备好订正文案 | 台账 | 需改**规范仓** `wlwl-spec-v1` 的源册 + 重建实现仓抄件 ⇒ 本轮 push 授权**不覆盖**该仓 |
| **SR-044 残余** 记忆化约束不了「互不相同」的调用路径（DAG 指数路径） | **本轮不实现，登记 + 方案草案** | 台账 + 草案 | 「展开预算 + 超限降级为 notice」引入的是**用户可见的新提示面** ⇒ 需规范侧「静态提示」条款与措辞成文 |
| **SR-053 残余** 平铺交替 ≥257 支仍塌缩 | **本轮不实现，单独立项** | 台账 + 草案（平衡交替树把路径压成 log₂ 支数） | 无界路径 ⇒ 贪婪热路径 O(n²) 回归风险；平衡树 ⇒ 编译器结构变更 |
| **SR-022** `expect_specific` 每次调用无条件 `clone` + `format!` | **修（零行为改动）**：判别式比较直接看 `self.peek()`（不再克隆）+ 调试文本**只在错误分支**物化 | 契约（线程局部确定性工作量计数）+ 负向验证 | 纯开销项，**不动任何可观察行为** ⇒ 无破坏性；判据用**确定性计数**（D13-092 禁墙钟比值），不是「感觉快了」 |
| **SR-023** `render_float` 对 `±inf` 输出 `inf.0` ⇒ `wlwl fmt` 的输出不可再解析 | **修（不改语言语义）**：`±inf` 的源码形态取 `1e309` / `-1e309`（能被解析器读回成同一个 `±inf`）；字面量源码渲染**下沉到 `wlwl-ast::source`** 与 SR-028 共用一份 | 契约 + 负向验证 | ⚠ `wlwl-formatter` **没有错误通道**（`format() -> String`）⇒ 原修法「显式拒绝并给诊断」在现架构下无处安放（改返回类型 = 改公共面 + 波及 CLI）；缺陷本体是「输出不可再解析」⇒ 改渲染即可；**零规范偏差**（§1.7 对浮点越界无条款，§1.6 的整数越界规则不外推） |
| **SR-028** AST 公开 `Display` 产出非法文本 + 两处注释失真 | **修**：`Display` **降级为 Debug 别名**（诊断形状，一眼可辨不是源码）+ 新增 `Literal::to_source() -> Option<String>`；订正两处失真注释 + 修同文件两处 GBK 乱码 | 契约 + 负向验证 + **公共面输出变更申报** | 「Display 复用 formatter 渲染」**不可行**（`wlwl-formatter` 依赖 `wlwl-ast`，反向依赖成环）⇒ 走「降级 + 显式 API」；连带修掉 `TypeExpr::display()` 的尖括号形态（规范 §2.6 明文「容器用方括号，**本规范不承认尖括号形式**」）⇒ **破坏性**（翻转 `api_surface.rs` 四条断言） |
| **SR-031** `REPEAT` / `PAD_*` 超大 n ⇒ allocator abort（无诊断、退出码无归属） | **修**：结果长度**在分配之前**判定 —— ① `n × len` 溢出 ⇒ `E0035`（§2.2 整数溢出抛 E0035）；② 超出**上限** ⇒ 同样 `E0035`；上限取 `wlwl_std::compress::MAX_DECOMPRESSED`（**同值同源，不另立第三个数字**） | 契约 + 负向验证 + **规范侧登记** | §10.5 的 `REPEAT` / `PAD_*` **只有签名、没有失败列** ⇒ 上限是**实现自定**护栏（同 `MAX_CALL_DEPTH` 体例）；⚠ 「结果长度超出上限」这一格**不在**规范 §11.3 的 `E0035` 行里（该行只写「整数运算溢出；浮点转整数越界」）⇒ **登记为差异项**，规范侧需补一行（**跨仓，本轮不做**） |

**同批附带决定**：
- **版本号**：`[Unreleased]` 仍未定版号 —— 本轮**不发版、不打 tag**（发版时由业主定版号并同步 `impl/Cargo.toml`）。
- **push 范围**：仅本仓 `main`；规范仓、tag、release **不在**本次授权内。
- **全量门禁**：本机无完整读数（两次超时，见 §11.0）⇒ **push 后 CI 三平台是首个完整全量检查**；在 CI 出读数前，任何「全绿」表述都不成立。

### 11.2 本机全量门禁的实测基线（2026-12-07）

> 起因：两次全量 `cargo test --locked --all-targets --no-fail-fast` 分别在 **2400s** 与 **3600s** 上限被终止 ⇒ 「本机全量门禁」不可用。这条把**成因与处置**写成可复现的记录，避免下一个人重复踩。

**逐 target 实测**（把 160 个测试二进制逐个单独跑、每个 120s 上限、2 路并行）：

| 读数 | 值 |
|---|---|
| 测试二进制总数 | **160**（lib + integration + bench） |
| 120s 内跑完 | **142** |
| 超过 120s | **18**（`json_contract` · `failure_surface_contract` · `fs_atomic_lock_meta_contract` · `sanitize_contract` · `eval_semantics_contract` · `regex_cache_contract` · `encode_contract` · `path_contains_contract` · `collection_contract` · `http_w18_contract` · `net_contract` · `regex_contract` · `text_contract` · `wlwl_eval`（lib，922 例）· `str_format_contract` · `collection_regression` · `test_contract` · `str_math_contract`） |
| 跑完但最慢的三个 | `accumulator` 140.7s · `complexity_cost_contract` 116.6s · `eval_dict_key_contract` 103.6s |
| **单跑实测（决定性）** | `json_contract` **单独**跑（不并发）= **308.1s / 49 passed / 0 failed** ⇒ **慢但会跑完，没有死锁** |

**成因**（三条，按影响排序）：
1. **本机 CPU 常驻被桌面应用占掉 60~80%** —— 采样到的 top 进程正是 `MiniMax Code`（多进程，累计 CPU 624+327+301+104 s）与 `Edge`（390+299 s）⇒ **门禁跑的时候，占 CPU 的大头是本会话自己**。
2. **Defender 实时保护开着**（排除路径需管理员权限才可见）⇒ 测试大量 spawn 进程 + 落临时文件（fs / temp_scratch / socket 套件）⇒ 每次 spawn 都要挨一遍扫描。
3. **debug 构建 + 2 路并发 × 每路 12 线程**（本机 12 逻辑核）⇒ 过度订阅，耗时再放大。

**反证**：CI 跑的是**同一条**命令（`cargo test --locked --all-targets`，**debug、非 release**，`ci.yml:383`）却能跑完 ⇒ 差异是**本机环境**，不是代码。

**处置（已在用）**：
- **全量验收交给 CI 三平台**（唯一可复现的全量判据）；**本机只跑相关 target**（改动涉及哪个 crate 就跑哪个 crate 的 tests，单次 1~3 分钟可接受）。
- ⚠ **禁止**用「直接跑 `target/debug/deps/*.exe`」的方式做门禁：那样会缺 cargo 提供的构建前置（实测 18 个 target 假失败于 `wlwl binary not found`），且 bin 目标会被执行（`gen-appendix-g` 曾因此在源码树里写出散落副本 —— 已由 **SR-060** 修掉）。

### 11.3 CI 红门禁链的实测归因（2026-12-07 · 逐次查证）

> **起因**：业主问「健康可控吗」⇒ 去查远端 CI，发现 **`#352` 起到 `#359` 连续 8 次 CI 全红**，且**每次红在不同的门禁**。本节把每一次的红、归因、处置写成可复现的记录 —— 因为「CI 全红」这件事本身此前**无人记录**。

| run | 提交 | 红在哪个门禁 | 归因 | 状态 |
|---|---|---|---|---|
| #352 | `45216a1` 审计报告 | `cargo-deny check` | 依赖漂移（见下 ③） | 随 ③ 一并消解 |
| #353 | `6017344` SR-001 | `cargo-deny check` | 同上 | 同上 |
| #354 | `e517eee` SR-002/003 | `cargo-deny check` | 同上 | 同上 |
| #355 | `b78967a` SR-014/015/016 | `cargo doc --no-deps -D warnings` | **文档链接指向私有项**（见下 ②） | ✅ 已修 |
| #356 | `3dc3acd` 裁决台账 | `cargo fmt --check` | **我的 SR-060 守卫未按 rustfmt 折行**（见下 ①） | ✅ 已修（`696e40c`） |
| #357 | `87c9217` SR-025/026 | `cargo fmt --check` | 同上 | 同上 |
| #358 | `4fc0634` SR-059 | `cargo fmt --check` | 同上 | 同上 |
| #359 | `696e40c` fmt 修复 | `cargo doc --no-deps -D warnings` | 同 ② | ✅ 已修（`9e7296e`） |

① **fmt 红（#356–#358）= 我的责任**：加 SR-060 守卫后只复跑了测试、**漏跑 fmt 门禁** ⇒ `gen_appendix_g.rs:89` 那行超长未折行。已修（只对该文件跑 `rustfmt --edition 2021`，不跑 `cargo fmt -p` 以免动到并行 agent 的文件）⇒ **CI #359 的 fmt 步已通过**（实测：该 run 的失败步骤从 #9 变成了 #11）。
② **cargo doc 红（#355、#359）= 文档链接指向私有项**：`RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` 在本机**复现**（exit 101），7 处 —— `wlwl-types/src/matchx.rs:64`（`LitKey::Num` / `NumKey`，SR-012 那批引入）、`wlwl-ast/src/stable.rs:60/65/71/76`（`strip_spans` / `canonical_text` / `hash_canon` / `build_node`，SR-024 那批引入）、`wlwl-std/src/sanitize.rs:123`（`json_key_text`，SR-019 那批引入）⇒ 全部改为**普通代码跨度**（去链接）⇒ 本机复跑 **exit 0**。
③ **cargo-deny 红（#352–#354）= 依赖漂移 + 触发路径不可达**：`serde_json` 两条漏洞公告（`RUSTSEC-2026-0649` 「Deserializing RawValue from Map skips JSON validation」· `RUSTSEC-2026-0650` 「Parsing Value from untrusted input can overflow stack」）。根因之一 = **`impl/Cargo.lock` 不入库**（审计报告 §3 已登记的「主 workspace 依赖集未冻结」）⇒ 每次 CI 都**重新解析**依赖 ⇒ crates.io 一发新版就被吸进来。**处置不是「等补丁」，而是「登记为不可达 + 防御性」** —— 逐条查证（不是推测）：① 全仓零处 `RawValue` / `raw_value`；② 依赖图里 serde_json 实际启用特性 = **`default,std`**（`cargo tree -f "{p} {f}" -i serde_json`）⇒ **`raw_value` feature 未开** ⇒ `serde_json::value::RawValue` 类型在本仓构建里**根本不存在**；③ 公告 0650 的触发机制（输入带 `$serde_json::private::RawValue` 魔法键 ⇒ 绕过 128 层深度上限）在 serde_json 源码 `src/de.rs` 里**整段被 `#[cfg(feature = "raw_value")]` 包住** ⇒ feature 未开时该魔法键只是普通字符串键、**深度上限照常生效** ⇒ 公告描述的「绕过深度限制」在本仓**不可能发生**。⇒ 已在 `impl/deny.toml` 的 `[advisories] ignore` 里**按仓里现成体例**（rustls 那四条）登记两条 + 事实理由 + 「上游修复后删除」的提醒。**本机复现**：登记前 `cargo deny check` **exit 1**（两条都报）→ 登记后 **exit 0**。⚠ **两条其实都已被 1.0.157 修复**（公告的 `[versions] patched = [">= 1.0.157"]`；该版本 2026-12-07 03:08 UTC 发布）⇒ CI 的全新解析**根本不会触发**它们 ⇒ 登记是**防御性**的（解析落到 <1.0.157 时仍不红）。⚠ 登记 ≠ 认定无害：只登记「本仓不可达」这一个事实；**一旦本仓开始用 `RawValue`，或上游把那段处理移出 feature 门控，这两条必须立刻重新评估**。
④ **CI 已连续 8 次全红且推送一直绕过必需检查**（远端每次提示 `Bypassed rule violations … 4 of 4 required status checks are expected`）⇒ **分支保护形同虚设** ⇒ 这就是「红着也能一直推」的机制。是否收紧属仓库治理决策，**不在本轮授权内** ⇒ 登记待办。

⚠ **治理面的隐患（非缺陷，但该记）**：每次推送远端都提示 `Bypassed rule violations for refs/heads/main: 4 of 4 required status checks are expected` ⇒ **分支保护的必需检查被一直绕过** ⇒ 红门禁**不会拦住推送**。这解释了「连续 8 次全红却仍在推」这件事。是否收紧（禁止绕过 / 要求检查全绿才许推）属仓库治理决策，**不在本轮授权内** ⇒ 登记待办。

#### 11.3.1 2026-12-07 当天的推进与**仍然卡住的一环**

| run | 提交 | 逐步结论 | 说明 |
|---|---|---|---|
| #359 | `696e40c` fmt 修复 | fmt ✅ · clippy ✅ · doc ❌ | ⇒ **fmt 修复在 CI 上确认生效**（失败步从 #9 移到 #11） |
| #360 | `9e7296e` doc 修复 | fmt ✅ · clippy ✅ · **doc ✅** · deny ❌ | ⇒ **doc 修复在 CI 上确认生效**；失败步推进到 #13 |
| #361 | `81018f5` 台账入账 | 同上 | 同上 |
| #362 | `4229b24` deny 登记 | 同上（deny ❌） | ⇒ **登记与这次红无关**（#356–#361 没登记也红） |

**仍然卡住的一环 = `cargo-deny check`（第 13 步）**，已查到的硬事实：

- ⚠ **它在 CI 上只跑 1 秒**（10:03:41→10:03:42）⇒ 失败发生在**公告分析之前**（真正的分析要先克隆 advisory-db，耗时几十秒）⇒ 是**配置 / 依赖解析层**的早退，不是「判定某条公告不通过」。
- ⚠ **本机复现不出来**：按 CI 原序列复现（`cargo generate-lockfile` → `cargo metadata --all-features --locked` → `cargo deny --locked --all-features check`）**exit 0**；**镜像图**（serde_json 1.0.156）与 **crates.io 直连图**（1.0.157）**都是 exit 0** ⇒ 排除了「锁文件与 `--all-features` 冲突」「公告命中」「配置解析失败」三种可能。
- ⚠ **两条 serde_json 公告其实都已被 1.0.157 修复**（公告 `[versions] patched = [">= 1.0.157"]`）⇒ CI 的全新解析**根本不会触发**它们 ⇒ `deny.toml` 里的登记是**防御性**的（解析落到 <1.0.157 时仍不红）。
- ⇒ **缺的一环只有一样**：CI 那一步的**原文输出**。API 日志端点要鉴权、公开页面的按步日志端点对未登录返回 404 ⇒ **需要业主从 run 页面复制那几行**（或 `gh run view --log-failed`）。

⚠ **还有一件更要紧的事**：deny 之后 **10 道门禁至今一次没跑过**（#14 conformance · #15 主测试 · #18 Python §5.4 · #19 状态列↔契约表 · #20 check-appendix-a · #21 real-ai check · #22 TLS extension · #23 cargo bench smoke）⇒ **即使 deny 立刻修好，「审计批第一次拿到完整 CI 读数」这件事也还没到**；本机全量又跑不完（§11.2）⇒ 完整验收**只能靠 CI**，这是接下来所有工作的前提。

⚠ **段九基准（`benches/baseline.txt` 段九）重测的处置**：SR-053 把 `PRIO_MAX` 由 64 改 256 ⇒ 每次 `Split` 分叉的 `prio` 克隆量 **64 → 256 字节（×4）**，**线性结论不变**（路径仍被封顶 ⇒ 仍是 O(n)），**变的是常数因子**。该段的墙钟读数是**在 64 下测的** ⇒ 已就地标注「待重测」。⚠ 但**重测不能在当前这台机器上做**：本机 CPU 常驻被桌面应用占 60~80%（§11.2）⇒ 墙钟读数会把噪声当成回归。D13-092 的纪律是「优化结论用**确定性工作量计数**，不用墙钟比值」⇒ **可复现的结论应是那句确定性事实**（每次分叉多拷 192 字节），而**墙钟行数要在同一方法（release + criterion 20 样本 + Windows MSVC）、同一台**安静**机器上重测**才可入档 ⇒ 列为待办（本轮不测，也不假装测过）。

⚠ **因此要更正一句此前的话**：本报告 §11.2 写的「push 后 CI 三平台是首个完整全量检查」在本轮**不成立** —— CI 从 #352 起就没绿过，**审计批（P0 3 条 + P1 18 条）从未拿到过一次 CI 全绿读数**。这是本轮最重要的治理发现。

#### 11.3.2 2026-12-08：**CI 红门禁的真正位置查到了**（本机复现 ⇒ 已修）

> 起因：上一批（`72fe344`）推送后，业主问「CI 还是红的吗、卡在哪」⇒ 查 run 的 **jobs/steps API**（不需要鉴权、也不需要日志端点）⇒ **失败步骤直接读到了**。

| run | 提交 | 三平台同款红在 | 说明 |
|---|---|---|---|
| #48044654833 | `72fe344` 上一批 | **第 11 步 `cargo doc --no-deps -D warnings`** | ⚠ **不是 `cargo-deny`** —— `cargo-deny check`（第 13 步）在这次 run 里是 **skipped**（被前面红掉之后**根本没跑**）⇒ §11.3.1 里「0～1 秒早退」的说法来自**更早**的 run，**不能**套到这次 |
| #48053519142 | `dc50f77` 本批第一条 | 同上 | 同一处 ⇒ 同一原因 |
| #48053792642 | `9c1631d` **doc 修复** | —— | ⏳ 读数待出（**这是自 #352 起第一次有机会跑过第 11 步**） |

**根因（本机复现，exit 101 → 修完 exit 0）**：`impl/crates/wlwl-std/src/process.rs:215` 与 `:234` 的公开文档里把 **`kill_tree`（私有函数）写成了 intra-doc 链接** `[`kill_tree`]` ⇒ `rustdoc::private_intra_doc_links` 在 `-D warnings` 下报错 ⇒ **三平台同款红在第 11 步**。⚠ **这两处是上一批 SR-058 引入的**（`taskkill` 全限定路径那条）⇒ **是我的责任**，与本批无关，但**卡着所有人的 CI**。

**处置**：私有项**不写 intra-doc 链接** ⇒ 改为普通代码跨度，并**就地写明**「为什么不能写成链接」（免得下一个人写回去）。**零行为改动**（只改注释）· 提交 `9c1631d`（已推）。

**第 13 步（`cargo-deny check`）的实测归因（2026-12-08，链子第一次跑到这儿）**：run #48053901566（head `8b53d67`）三平台同款，**失败步骤耗时 0～1 秒**（macOS `11:53:32→11:53:32` · Ubuntu `11:53:11→11:53:11` · Windows `11:54:42→11:54:43`）⇒ **瞬时失败**。本机**逐项排除**（每条都是实测，不是推测）：

| 可能原因 | 排除方式 | 结果 |
|---|---|---|
| 版本不一致 | 本机 `cargo-deny --version` = **0.20.2**；crates.io 上 0.20.x 的最高版就是 0.20.2（最新已到 0.22.3，但 CI 的 `^0.20` 取不到它） | **排除** |
| 配置解析失败 | 本机同一份 `impl/deny.toml`（cargo-deny 0.20.2） | **排除** |
| 公告命中 | 本机用**今天拉下来的最新公告库**（`advisory-dbs/advisory-db-3157b0e258782691` @ `35cac1c5` · **2026-12-08 12:47**）跑 ⇒ `advisories ok` | **排除** |
| 锁文件陈旧 / `--locked` 冲突 | 本机按 CI 原序列：`cargo generate-lockfile`（**crates.io 直连**，新解析出 reqwest 0.12.28 / thiserror 1.0.69 / toml 0.8.23 / getrandom 0.3.4）→ `cargo deny --locked --all-features check` ⇒ **exit 0**（`advisories ok, bans ok, licenses ok, sources ok`） | **排除** |
| 公告库克隆失败（**当前的首要假设**） | cargo-deny 0.20 用 `gix` 取公告库（**不 spawn git**）⇒ 网络/DNS/TLS 一失败就是**瞬时**报错，与 0～1 秒的读数吻合；⚠ **未拿到日志 ⇒ 仍是假设** | 待证 |

⚠ **仍然只差那几行**：日志端点（`/actions/jobs/{id}/logs`）要鉴权、check-run 的 `output`/`annotations` 都是空 ⇒ **需要业主从 run 页面复制 `cargo-deny check` 那一步的输出**（现在这一步**真的会跑**，输出很可能只有 1~3 行）。⚠ 若确认是公告库取不到 ⇒ 修法方向是**在 CI 里缓存/固定公告库**（`Swatinem/rust-cache` 缓存 `$CARGO_HOME/advisory-dbs`，或 `[advisories] db-urls` 指镜像），**但不在拿到日志前动手**（不猜着改 CI）。

**2026-12-09（业主授权后）**：**把「等人工贴日志」这个卡点拆掉了** —— `.github/workflows/ci.yml` 的 `cargo-deny check` 一步改为：全量输出 `tee` 到 `deny.log` + **失败时逐行发 `::error::` annotation** ⇒ annotation 可从 check-run 的 annotations 端点**无需鉴权**读到 ⇒ **下一次这条门禁红时，我自查即可**（不必再等人工复制）。⚠ **只改这一步**、**不改判定标准**、**不猜根因**（不缓存公告库 / 不固定 db-urls / 不动 `deny.toml`）。

⚠ **2026-12-09 当天的实测与订正（重要）**：run #48316185390（head `8ad1cd3`，含该改动）**三平台的红点读到了**：ubuntu 与 windows ⇒ 第 11 步 ✅ · 第 12 步 ✅ · **第 13 步 ❌** · 第 14 步 skipped；**macOS 那一列是 `cancelled`**（annotation：「The job was not acquired by Runner of type hosted even after multiple attempts」+「Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times」⇒ **macOS 的第 13 步结果未知**，属**外部容量原因**，另记）。

⚠⚠ **但「机器可读」这层第一次落地**没生效** ⇒ 一条 annotation 都没发出来 ⇒ 根因不是 cargo-deny，是**我的机制自己有 bug**：**GitHub 的 bash 默认带 `-e`** ⇒ `cargo deny` 一失败，**整条管道直接中断步骤** ⇒ 后面那圈 `::error::` **根本没跑到**。⇒ **同一次落地里那句「本地自检通过」是不充分的**：本地脚本**没在 `-e` 下跑**（而且脚本自己造了假 `cargo` ⇒ 第二个分支的替身被自己覆盖 ⇒ 另有一次假绿）⇒ **自检必须复刻 runner 的 `-e` 语义**。⇒ **修法**：失败管道前 `set +e`、取回 `${PIPESTATUS[0]}` 后 `set -e` 恢复、再发 annotation、最后 `exit "$status"`。**重验（`bash -e` 下）**：失败分支 EXIT=1（5 条 annotation 逐行发出）· 成功分支 EXIT=0（不发 annotation）✔。

⇒ **`cargo-deny` 的根因仍然未知**（四路排除已做完）⇒ **等下一次 run 的 annotation 到达即可定位** —— 那时不需要任何人贴日志。

### 11.4 批次三剩余 5 项 · 立项材料（2026-12-07 起草）

> 这 5 项**都不是「接着修」能推进的**，而是**立项**动作：要么需要一次规范仓发版窗口（新诊断码 / 新条款），要么需要一份 ADR（语言级语义裁决），要么需要跨仓 push 授权。下文是**方案与裁决点**，不是既成结论 —— 每条都标明了「产出物」与「需要的裁决」。

#### （1）SR-033 + SR-042（+ SR-034 建议同批）⇒ **ADR-0036「表示层 Rc 化与调度热路径」**

| 项 | 内容 |
|---|---|
| **目标** | 消掉求值热路径的**深拷贝**：变量读 clone 整值（Array 深拷）、每次调用克隆全部 caller 作用域表、闭包创建克隆全环境（SR-033）；`begin_run` 每次 `task.body.clone()` 深拷整棵 AST、每步 clone 整段 AST、`enqueue` 线性查重、三个到期/唤醒全表扫（SR-042） |
| **现状与坐标** | `wlwl-eval/src/lib.rs:9457` + `wlwl-value/src/lib.rs:1736`、`:12547`、`:9657`（SR-033）；`runtime.rs:700-701`、`:11539-11552`、`:662-666`、`:756-768`、`:1548-1592`（SR-042） |
| **已完成的一块** | **SR-024**（`stable_tree` 自底向上）**已修**（2026-12-07）⇒ 它是本 ADR 的**方法学样板**：确定性工作量计数 + 「摘要逐字节不变」的行为守卫 |
| **方案骨架** | ① `Array` / `String` 走 `Rc` + **写时复制**（字典已是该形状 —— X-04 / ADR-0035）；② 调用帧的作用域表共享（`Rc`）；③ 任务体 / 段 AST 改 `Rc<Expr>` 共享；④ `enqueue` 查重配 `HashSet`；⑤ 到期扫描用最小堆 |
| **风险与代价** | ① **写时复制必须保住 §19.1 值语义**：「值相等但身份不同」的现有观测（`==`、数组/字典的插入序、闭包捕获语义）**逐字不能变**；② 作用域表改 `Rc` ⇒ 引入**跨调用的可变别名**，不配写时复制会直接破 §19.1；③ 闭包捕获环境是 `Rc` 强引用环（SR-034）⇒ Rc 化会让环**更严重** ⇒ 建议**把 SR-034 并入本 ADR**（降 `Weak` 或登记为已知偏差），否则等于把两个缺陷叠在一起 |
| **产出物** | **`docs/adr/0036-representation-rc-and-scheduler-sharing.md`**（Proposed，**已起草 2026-12-07**；含 D1 的**值语义不变量清单 I1–I8** 与 D2–D4 的推荐口径、§6 验收判据、§7 四步实施顺序）⇒ 待业主裁决后进入实施 |
| **需要的裁决** | **D1** 值语义不变量清单（哪些观测必须逐字不变 —— 属语言级语义裁决）；**D2** 闭包捕获用 `Weak` 还是保留强引用（与 SR-034 绑定）；**D3** SR-034 是否并入本 ADR；**D4** 是否与 `ADR-0025`（数组二次代价路线）/ `ADR-0035`（字典哈希索引）合并成一份 |
| **验收判据** | 确定性工作量计数（拷贝的元素个数 / 作用域表克隆次数 / AST 节点克隆次数 —— 计量点收在**结构内部**）+ **负向验证**（关掉共享 ⇒ 计数回升）+ 行为守卫（`==` / 插入序 / 闭包捕获的现有契约逐字不变） |
| **是否需要规范发版** | **不需要** —— 纯实现层 ⇒ **可与下面两条并行推进** |

#### （2）SR-006 ⇒ 解析 / 词法 / 格式化的递归深度上限（需规范窗口）

| 项 | 内容 |
|---|---|
| **目标** | 把「深层嵌套 ⇒ 栈溢出 abort（**无诊断、退出码不在规范表内**）」收口 |
| **现状与坐标** | `wlwl-parser/src/lib.rs:770/2688/679`、`wlwl-lexer/src/lib.rs:1228/1263/878`、`wlwl-formatter/src/lib.rs:453`、`wlwl-ast/src/stable.rs:82`；审计实测：括号 **34000 层 OK / 36000 层崩**（`STATUS_STACK_OVERFLOW` 0xC00000FD，**不是 101**、无诊断），`check` / `run` / `fmt` 三路皆崩 |
| **难点** | 语言册 §0.4「**必须接受所有一致程序**」⇒ 直接加上限会**拒绝一致程序** ⇒ 必须有**规范条款**（上限是多少、报什么码） |
| **方案选项** | **A（推荐）**：新增**诊断码**（静态段 `E0110–E0116` 之后的下一个，如 `E0117`「嵌套过深」）+ 规范条款「解析/词法/格式化的结构嵌套上限 N，超限报 E0117」+ **按 eval 侧同款流程标定 N**（eval 侧 `MAX_CALL_DEPTH=2000` 是「先标定、再取保守值」）。**B**：复用既有 `E0101`（stack overflow，**Internal 类**）⇒ 零新增码，但语义错位（那是运行时栈溢出，不是输入过深）且是内部类、不面向用户。**C**：不动（不推荐 —— 违 §11 失败可见） |
| **前置条件** | **规范仓发版窗口**（新码进 §11.2 码表）+ 实现仓「码表一致性」门禁（`spec_needle_scope_guard` / §5.4 接线表）同步 |
| **需要的裁决** | **D1** 选 A 还是 B；**D2** 上限 N 的标定口径（是否与 eval 侧 2000 同量级 —— 解析侧的递归帧比求值帧轻，理论上可以更大） |
| **验收判据** | 新增「嵌套深度达上限 ⇒ 报 E0117 而非 abort」的契约 + 负向验证（撤掉上限 ⇒ 复现 0xC00000FD） |

#### （3）SR-051 ⇒ fs 目录递归深度闸（与 SR-006 共用规范窗口）

| 项 | 内容 |
|---|---|
| **目标** | `WALK_DIR` / `MOVE` 跨设备回退的目录递归**无深度闸** ⇒ `\\?\` 长路径下可构造万层嵌套 ⇒ 栈溢出 abort |
| **现状与坐标** | `wlwl-std/src/fs.rs:720-832`、`:1033-1080`；⚠ 条目本身标「**疑似**」（需长路径前缀构造复现）⇒ **第一步是复现，不是改** |
| **方案** | ① 显式深度上限（**与 SR-006 共用同一个上限口径与诊断码** ⇒ 一次规范窗口解决两条）② 迭代化（显式栈）⇒ 无上限但改动大 |
| **需要的裁决** | **D1** 先复现还是直接按上限改（**建议先复现**：条目自身标「疑似」，未复现就改等于改一个可能不存在的问题）；**D2** 与 SR-006 是否共用上限与诊断码（**建议共用**） |

#### （4）SR-043 ⇒ 规范镜像 H.6 实现注订正（跨仓，需规范仓 push 授权）

| 项 | 内容 |
|---|---|
| **现状** | `docs/wlwl-spec-reference.md:3155-3157` 的附录 H.6 末段实现注称「参考实现当前**不**唤醒停泊在已关闭通道上的发送方」，与 §17.2.3 实现注、一致性册 §5.4 的 **X-01** 登记、以及代码现状（`channel.rs:242-255` 均已唤醒）**冲突** |
| **处置** | 规范仓**源册**订正 + 实现仓抄件用 `script/build_spec_reference.py` 重建（重建幂等） |
| **订正文案（起草，供规范仓窗口直接取用）** | 「本实现注称『参考实现当前不唤醒停泊在已关闭通道上的发送方』—— 与 §17.2.3 的实现注、一致性册 §5.4 的 **X-01** 登记、以及参考实现现状（关闭通道时**会**唤醒停泊的发送方，使其观察到 `ERR(kind="ChannelClosed")`）不符。⇒ 删去该断言，改为：『参考实现**会**唤醒停泊在已关闭通道上的发送方（见 §17.2.3 与 X-01）』。」 |
| **需要的裁决** | **无**（纯订正）—— 但**需要一次规范仓的 push 授权**（本轮授权只覆盖本仓 `main`，规范仓不在其中） |
| **验收** | 规范仓合并后实现仓重建抄件 ⇒ `spec_needle_scope_guard` / `stdlib_appendix_a_sync` / `check-appendix-a` 三道门禁绿 |

#### （5）建议的推进顺序

1. **SR-043**（纯订正、成本最低，且它是「规范文本与实现不符」的**硬矛盾**）—— 只差一次规范仓 push 授权。
2. **SR-006 + SR-051**（共用一次规范发版窗口 + 共用一个上限口径）—— 需两个语言级裁决 + 一次规范窗口。
3. **SR-033 / SR-042 / SR-034**（ADR-0036）—— 需 3~4 个语言级裁决，但**不需要规范发版** ⇒ **可与 1、2 并行**。

⚠ 三条都**不是**「等 CI 绿了才能开始」的：CI 只决定**能不能收口**，不决定**能不能开工**。但**收口**必须等 CI —— 所以顺序应是：**先把验收通道修通（cargo-deny 那一步），同时把 ADR-0036 与两条规范窗口的裁决材料备好**。

### 11.5 第二批（SR-022 / 023 / 028 / 031）的派工与复核经过（2026-12-08）

> 这一节记的是**过程事实**，不是结论 —— 目的是让下一个人知道「这四条为什么是主控亲手做的」以及「顾问在哪一步介入了」。

**派工的结局**：业主指示「现在就开这 4 波」后，波 1（SR-022/023/028）与波 2（SR-031/045）的两个 agent **撞 Token Plan 用量上限死在调研阶段、零代码改动**（与上一批波 1/2 同样的结局，见 `CHANGELOG.md` §十八 开头的记述）⇒ **SR-045** 由主控补做，本批**四条全部由主控亲手实施**。

**顾问复核（本批开工前）**：主控先把四条的真实坐标、规范依据、依赖关系核实清楚（**报告原坐标有 3 条不准**，已在 §6 各条订正），再带着**具体方案**（含每条的备选与代价）请示顾问。顾问**同意**主控的三条裁决（SR-023 只修渲染、SR-028 走「降级 + 显式 API」、SR-031 用上限 + `E0035`），并追加了 6 项**必须先做的核实**，全部已执行：

| 顾问要求的核实 | 执行结果 |
|---|---|
| SR-023 的往返必须**实测**（parse → format → parse） | ✅ 契约里逐条断言「输出能读回」+「读回值恒为 `±inf`」+「幂等」 |
| SR-023 的 `NaN` 处置**先查仓内有没有 panic 先例** | ✅ `wlwl-formatter` 已有 `.expect("one-line rendering is total")` 的不变量先例 ⇒ 沿用 `expect` 风格；另加**词法层契约**钉住「产不出 `NaN`」 |
| SR-028 的「无消费方」不能只靠 grep | ✅ 复查 `wlwl-cli`（无 `Literal` Display 消费方；只有 `Pattern` 的 span）；**代价**：`api_surface.rs` 的四条断言**钉住了旧的尖括号形态** ⇒ 翻转并申报 |
| SR-028 改注释后要**重读文件**（防编码损坏） | ✅ 文件经**字节级**检查为**合法 UTF-8**；改完再验一遍，另加**乱码守卫**契约 |
| SR-031 的上限**不许另立数字**，先查既有口径 | ✅ 复用 `wlwl_std::compress::MAX_DECOMPRESSED`（64 MiB），并由 `std.fs` 的 `MAX_WRITE_BYTES` 同款写法佐证 |
| SR-031 要查 `PAD_*` 调用点与其它 `repeat` 使用方 | ✅ 全仓只有 `builtin_repeat` / `pad_with` 两处分配点 |

**负向验证的做法**：四条**逐条**把修复还原成缺陷形态 → 跑对应契约 → 确认**必红** → 复原 → 复跑确认绿（复原后的文件用 `edit` 写回 ⇒ mtime 自动是新的；`Copy-Item` 会保留时间戳、必须手动推 mtime —— 这条坑上一批踩过一次）。

**这一批的门禁读数（本机实测）**：`wlwl-eval --lib` **922/0** · `wlwl-eval --test sr031_repeat_pad_limit_contract` **7/0** · `wlwl-ast`（含新契约 8 例）· `wlwl-parser`（含新契约 3 例）· `wlwl-lexer`（含新契约 2 例）· `wlwl-formatter`（含新契约 3 例）· `wlwl-types` · `wlwl-value` · `wlwl-std` **398 unit + 7 contract / 0** · `wlwl-ext` **12/0** · `wlwl-cli` **21 个 test 目标全绿**（含 `probe_suite` **196/196**）· `cargo fmt --all -- --check` **0 diff** · `cargo clippy --locked --workspace --all-targets -- -D warnings` **0 error**。

⚠ **两条过程事实**：① `wlwl-cli` 的 `probe_suite` **首跑红了 1/196、其后三次复跑全绿**（第三次 `pass=184 / deviation=12 / fail=0 / total=196`，且**只用了 22.9 s** —— 前两次慢跑分别 127 s / 205 s，差别全在**机器负载**）⇒ 该套件含**时序敏感**用例（sleep / 死锁 / 并发），满载时会偶发；本批改动**全是确定性**的 ⇒ 判为**环境性偶发**（首跑那条的用例名**未拿到** —— 首跑输出被过滤掉了）。② 本机跑 `wlwl-eval` **全量**集成测试约需 **2 小时**（§11.2 已判定「本机全量门禁不可用」）⇒ 本批按「**只跑相关 target**」执行 ⇒ **全量验收仍归 CI 三平台**。⚠ **CI 仍是红的**（`#352` 起连续全红；2026-12-08 已把「当前这一环」定位到**第 13 步 `cargo-deny`**（第 11 步 `cargo doc` 那处**已修**，见 §11.3.2）⇒ 它之后还有 10 道门禁**一次没跑过**）⇒ 本批**同样没有**拿到完整 CI 读数（见 §11.3.2）。

### 11.6 ADR-0036 **拍板单**（2026-12-09 起草 · 待业主逐条点头）

> 这份单子**只回答一个问题：D1–D4 各选哪个**。每条给「推荐 / 代价 / 不裁决会怎样」——
> 你不需要读 ADR 原文就能拍板；原文在 `docs/adr/0036-representation-rc-and-scheduler-sharing.md`（**Proposed**）。
>
> **它覆盖的发现**：SR-033（求值热路径深拷贝）· SR-034（闭包 `Rc` 环）· SR-042（调度热路径深拷贝 + 全表扫）⇒ **一次裁决解 3 条 P2**。
>
> ⚠ **规模提醒**（先说清，免得低估）：这是剩余 6 条里**工作量最大**的一条 —— 它要改 `Value` 的**表示层**（`Array`/`String` → `Rc` + 写时复制）⇒ 触及**所有**值语义路径。风险不在「改起来难」，在「**漏掉一处写时复制 = 静默的值语义破损**」（症状：改了 A 却看到 B 也变了）⇒ 验收只能靠 I1–I8 的行为守卫**全绿**（ADR §6 已定判据）。

| 裁决 | 推荐 | 代价 / 收益 | **不裁决的后果** |
|---|---|---|---|
| **D1**（语言级）：哪些观测必须**逐字不变** | 采纳 ADR §3 的 **I1–I8** 八条不变量 | 接受 = 这八条**任何一条都不许以「性能优先」为由破** ⇒ 实现路线与之冲突时是**路线作废**，不是改不变量。⚠ I1–I8 **全部指向现有规范条款**（§2.4 · §2.1 · §19.1 · §3.1 · §3.3 · ADR-0032）⇒ 裁决**不需要规范发版窗口**（只有新增超出现有条款的不变量才需要） | ADR 停在 Proposed ⇒ SR-033/042 **没有可依据的验收判据** ⇒ 不能开工（否则等于**无验收地改值语义**） |
| **D2**：闭包捕获的环（SR-034） | **选项①：捕获时快照**（把值复制进闭包环境） | 同时满足三件：消掉环 · **不引入可观察变化**（没有「upgrade 失败 ⇒ `NULL`」这种新行为）· 与「按值捕获」（I4）同向。⚠ **被排除**：② 特定绑定降 `Weak` ⇒ 被捕获绑定消失时闭包看到 `NULL` ⇒ **新增可观察行为**、需另一次裁决；③ 登记为已知偏差 ⇒ 泄漏留在仓里 | SR-034 继续挂着，且 **D3 的并入决定无从谈起**（分开做 ⇒ 症状先恶化） |
| **D3**：SR-034 是否并入本 ADR | **并入** | 范围变大 ⇒ 一个实施窗口多一条风险；但三条 P2 **一次收口**。⚠ **被排除**：分开立项 ⇒ 依赖顺序被锁死（必须先 Rc 化、再修环）⇒ **中间态最坏** | 同上 |
| **D4**：是否与 ADR-0025 / ADR-0035 合并 | **不合并** | 那两篇已随 v1.0 落地并**锁定实现面**（数组路线 · 字典索引）；本篇改的是**表示层**（跨值层 + 求值器 + 调度器）⇒ 独立成篇、三方在 **Related** 互引。⚠ **被排除**：合并 ⇒ 「已落地条款被后来者重开」 | 文档体例含糊（下次有人会问「这两篇是不是一回事」） |

**四步实施顺序与每步的风险画像**（ADR §7；**每步独立可收口**）：

| 步 | 内容 | 风险画像 |
|---|---|---|
| 1 | 值层**读路径**共享（`Array`/`String` → `Rc`；**写路径仍拷贝**） | **零行为风险** —— 读多写少场景直接受益 |
| 2 | 调用帧作用域表共享 + 写时复制（`LET`/`SET` 触发 COW） | 中 —— 写路径的 COW 触发点必须**一处不漏** |
| 3 | 调度侧：`Rc<Expr>` 共享 + `HashSet` 查重 + 最小堆到期扫描 | 中 —— 与语言语义解耦（调度器不产生用户可见值） |
| 4 | 闭包环境**快照化**（SR-034） | 低 —— 语义由 I4 钉住 |

⇒ **你可以只批第 1 步先开工**（D1 仍需先裁，因为它是全部四步的判据来源）。

**验收判据**（ADR §6，已定，不用再裁）：确定性工作量计数（**线程局部**、计量点收在**结构内部**）· **负向验证**（关掉共享 ⇒ 计数回升 ⇒ 守卫不是死测试）· **I1–I8 逐条行为守卫** · **禁墙钟比值**（D13-092）。

**我需要你回的四句话**（回一句也算，我不催）：

1. **D1**：采纳 I1–I8 ／ 要改哪几条
2. **D2**：① 快照 ／ ② Weak ／ ③ 登记偏差
3. **D3**：并入 ／ 分开
4. **D4**：不合并 ／ 合并

⇒ 你回完我就按上表顺序开工：每步一条**契约 + 负向验证 + 台账记账**，零新增诊断码、不留兼容开关。

### 批次一 · 建议本轮修（P0 全部 + 低成本高价值 P1）

| 项 | 工作量 | 说明 |
|---|---|---|
| SR-002 | 2 行 + 1 契约 | div/mod 溢出 |
| SR-003 | 2 行 + 1 契约 | TRY_* 唤醒 |
| SR-001 | 删 1 个循环 + 1 契约 | 闭包升级（⚠ 删除前跑全量确认无测试依赖旧行为） |
| SR-008 | 小 | Cell 快路径类型对齐 |
| SR-012 | 小 | 字面量模式改 values_equal |
| SR-019 | 小 | SANITIZE_SCRIPT 非 STRING 键序列化 |
| SR-020 | 1 行 | FFI 截断 |
| SR-004 / SR-005 / SR-007 | 小 | formatter 插值 / CR / 插值 span |
| SR-036 / SR-038 / SR-046 / SR-049 / SR-050 / SR-059 | 纯注释/文案 | 零行为改动，可随手带 |

### 批次二 · 登记或口径裁决（§10 清单的 6 条）

按一致性册 §5.4 体例逐条登记（或收敛）；SR-018 建议给收敛路线，SR-017 建议直接修（io.rs 已有先例）。

### 批次三 · 单独立项

- SR-006（解析/词法/formatter 深度标定 —— 照 eval 侧「标定 + 保守取值」流程）
- SR-014 / SR-015 / SR-016（并发语义三条：取消扫描、死锁检测盲区、AWAIT 口径 —— 各需契约夹具）
- SR-033 / SR-042 / SR-024（表示层 Rc 化 —— 三条同根「表示与语义分离」，建议一个 ADR 一批做）
- SR-044（check 记忆化）、SR-051（fs 深度闸）、SR-056（LSP 帧上限）、SR-053（regex PRIO 定案用例）
- **规范侧**：SR-043（镜像 H.6 实现注订正 —— 同步规范仓源册，实现仓抄件随 `build_spec_reference.py` 重建）

### 测试盲区（本轮发现暴露的守卫缺口，修时顺带补）

1. 「调用函数后再 `SET` 不可变绑定」—— SR-001 正是从这个盲区漏进来的。
2. TRY_* 与停泊对端并存的契约 —— SR-003 同。
3. formatter 插值字符串 fixtures —— SR-004 同。
4. 字符串内部裸 CR —— SR-005 同。
5. ≥64 层嵌套交替的正则用例 —— SR-053 定案所需。
6. 字面量模式跨型相等（`MATCH(1.0, [[1, …]])`）—— SR-012 同。
7. 控制流构造携带未消费令牌的形态 —— SR-011 同。

---

## 12 附录 · 与仓库既有结论的衔接

- 本报告不重复 v0.12.0 审计（已归档 [`../history/wlwl-v0.12.0-release-audit-20261026.md`](../history/wlwl-v0.12.0-release-audit-20261026.md)）的 22 条事实；其 P0①–④ 与 R-1…R-8 修复批次经本轮抽查**全部确认在位**。
- 本报告与收口批门禁读数（run #341 三平台全绿、13 道门禁）不冲突 —— 本轮发现全部是**全量测试与三平台 CI 都覆盖不到的语义角落**（SR-001 的形态现有测试恰好绕开、SR-002/003 无对应用例、其余多为边界与登记缺口）。
- 行号以 HEAD = `b3bfad6` 的工作树为准。
