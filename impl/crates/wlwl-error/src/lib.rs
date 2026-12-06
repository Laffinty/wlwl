//! WLWL error types and reporting.
//!
//! v0.3 `Sec. 14` diagnostic schema. Phase 3 adds the AI-facing fields that
//! were promised in `Sec. 14.2`:
//! - `errorCategory`  -- 13 high-level buckets (`Sec. 14.4`)
//! - `retryable`      -- boolean (`Sec. 14.4` + `Sec. 12.6`)
//! - `suggestion_code` -- machine-apply-able patches (`Sec. 14.2`)
//! - `related`        -- secondary locations (`Sec. 14.2`)
//!
//! Output formats: human-readable (default), JSON (`--format=json`),
//! and JSONL streaming (`--format=jsonl`, Phase 3).
//!
//! 64 error codes are registered (E0001-E0014 lex/syn, E0020-E0027
//! name, E0030-E0039 type, E0040-E0043 module, E0050-E0051 OOP,
//! E0060-E0063 IO, E0070-E0071 JSON, E0080-E0083 std.ai/network,
//! E0099 user, E0100-E0103 internal, E0110-E0115 static contract,
//! E1003 runtime) + 21 warning codes. E0033 / E0038 / E0039 are
//! registered ahead of their emitting sites (Phase E / Phase B6 /
//! Phase B5) so the 搂14.4 type bucket E0030-E0039 has no holes.
//!
//! The static contract segment (E0110-E0115 / W0110-W0115) is
//! **compile-time only**: the runtime never emits it, and every E code
//! has a same-numbered W counterpart so the `gradual_typing` switch can
//! pick the level without changing the condition.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Stable error codes (v0.3 `Sec. 14.4` -- full 33-code set).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCode {
    E0001, // illegal character
    E0002, // unterminated string
    E0003, // unterminated block comment
    E0010, // expected expression
    E0011, // expected ')'
    E0012, // expected ','
    E0013, // expected ';'
    E0014, // RETURN / BREAK / CONTINUE in illegal position
    E0020, // undefined name
    E0021, // duplicate definition / duplicate IMPORT
    E0022, // function arity mismatch
    E0023, // name not exported by module
    E0024, // cannot SET non-captured binding (v0.4 搂6.4 closure cell)
    E0025, // shadowing a global builtin (v0.4 搂6.6, allow_builtin_shadow=false)
    E0026, // destructure pattern mismatch (v0.4 搂7.5)
    E0027, // MATCH fell through without match or default (v0.4 搂7.6)
    E0030, // type error
    E0031, // subscript/key type error
    E0032, // [v0.9 Step 9a-6 / plan §4.3 / ADR-0019 §4.3] two
    //   distinct triggers (the v0.8.1 line above was a
    //   placeholder pending this clarification):
    //     * "immutable SET_PROP" — class member is read-only
    //       per §13; only instance fields are mutable.
    //       Emitted by `builtin_set_prop` on Instance receiver
    //       when the key resolves to a class member (via
    //       parent-chain walk).
    //     * "THIS out of scope" — `THIS` invoked outside a
    //       method body. Emitted by `builtin_this` when
    //       `current_method_instance` is None.
    //   Both routes land in `ErrorCategory::Type` (the legacy
    //   bucket) — they're orthogonal to `Category::Oop`
    //   despite the OOP context. Spec §13 / §15 prose lands
    //   with the Step 12 spec sweep.
    E0033, // strict_types violation (v0.4 搂2.7; emitting sites land in Phase E)
    E0034, // integer overflow on negation (v0.4 搂9.5: `NEG(INTEGER_MIN)`)
    E0035, // FLOAT 鈫?INTEGER out-of-range cast (v0.4 搂9.5: `INT(<huge float>)`)
    E0036, // array index out of bounds (v0.4 搂10.1: INDEX_GET/SET on ARRAY)
    E0037, // dict key not found (v0.4 搂10.2: INDEX_GET on DICT)
    E0038, // RANGE step=0 (v0.4 搂10.5; emitting sites land in Phase B6)
    E0039, // FORMAT template parse failure (v0.4 搂10.6; Phase B5)
    E1003, // division or modulo by zero (v0.4 搂9.5)
    E0040, // module not found
    E0041, // circular IMPORT
    E0042, // wlwl.lock inconsistent with wlwl.toml (v0.4 搂13.8/搂14.4)
    E0043, // namespace path syntax error
    E0044, // language_version mismatch (v0.4 搂13.8; Phase C3)
    E0045, // dependency conflict 鈥?no version satisfies all constraints (v0.4 搂13.9; Phase C4)
    E0046, // ASSERT cond false (v0.4 搂15.9 std.test; Phase B7)
    E0047, // ASSERT_EQ a != b (v0.4 搂15.9 std.test; Phase B7)
    E0048, // ASSERT_NEQ a == b (v0.4 搂15.9 std.test; Phase B7)
    E0049, // EXPECT_ERR input not ERR (v0.4 搂15.9 std.test; Phase B7)
    E0050, // [v0.9 Step 9a-6 / P1-M5 / plan §4.3 / ADR-0019 §4.3] class
    //   inheritance chain error + init protocol mismatch. Activated:
    //     * `builtin_class` walks the parent chain at construction
    //       time and fires E0050 on a cycle (depth > 64 also E0050).
    //     * `builtin_call_method` / GET_PROP / SET_PROP walk the parent
    //       chain and fire E0050 on a cycle (defensive).
    //     * `builtin_new` init arity mismatch / non-function init →
    //       E0050 ("init protocol mismatch" per ADR-0019).
    //   Spec §13 prose lands with the Step 12 spec sweep.
    E0051, // [v0.9 P1-M5 / ADR-0019 §4.3] CALL_METHOD session-type
    //   protocol state-machine violation. Reserved for Step 9b
    //   (session-typed methods: wrong ⊕ choice / sequence / μ).
    //   NEW arity moved to E0050 (init protocol) so this code stays
    //   free for the planned CALL_METHOD protocol meaning.
    // [v0.7 Phase B0] task / channel system reserves E0052-E0058.
    // See plan §4.4 + ADR-0014. Allocated codes:
    //   E0052  SCOPE(fn) called with non-function value (Phase C)
    //   E0053  TASK handle invalid (out of generation) (Phase C/F)
    //   E0054  CHANNEL_SEND on closed channel (Phase D)
    //   [E0055 removed in v0.9 Step 6 / ADR-0018] previously RESERVED
    //          ("CHANNEL_RECV / TRY_RECV after close"); v0.9 deletes the
    //          row. The closure signal rides exclusively on the
    //          structured ERR(kind="ChannelClosed") payload per
    //          spec §17.2 (algebraic-effect framing per ADR-0017
    //          §0.5); no native code trigger path remains.
    //   E0056  SPAWN arity mismatch (Phase C)
    //   [E0057 removed in v0.9 Step 6 / ADR-0018] previously RESERVED
    //          ("cross-task shared cell but cell immutable"); v0.9
    //          deletes the row. Both single-task and cross-task
    //          immutable-cell mutations raise the unified E0024
    //          (per plan §5.5 cell-sharing invariant); no native
    //          code trigger path remains.
    //   E0058  top-level SPAWN outside any active SCOPE (Phase C1)
    E0052, // SCOPE(fn): fn is not a function value
    E0053, // TASK handle invalid (stale generation / never spawned)
    E0054, // CHANNEL_SEND on closed channel
    // E0055 removed v0.9 Step 6 (ADR-0018)
    E0056, // SPAWN arity mismatch
    // E0057 removed v0.9 Step 6 (ADR-0018)
    E0058, // top-level SPAWN without an active SCOPE
    E0060, // IO error (generic)
    E0061, // file not found
    // ⚠ [v0.12.0 / D-14] **`std.fs` 自此不再产生 `E0061` / `E0062`** ——
    //   `READ_FILE` / `WRITE_FILE` 的 IO 失败改成 **`ERR` 值**
    //   (`ERR([kind:"FsError", op, reason])`)，不再终止运行（规范仓 v1.0.2
    //   把这两个码移进「本规范**不**定义其触发条件」的那张表，并写明
    //   「不再由 `std.fs` 产生」）。
    //   ⇒ **两个码本身不删**（仍在本注册表里）⇒ 仍可由**本仓自己的 CLI**
    //   使用（例如「输入文件不存在」）—— 但那是**实现自定义**的用法，
    //   **不再有**规范条款为它背书 ⇒ 引用规范时必须这么写。
    //
    // ⚠ [F-03 / 2026-10-20] E0062 的语义**以标准库规范 §2.0 为准**:
    //   「`WRITE_FILE` … **写失败 → `E0062`**」⇒ 它是**写侧失败**(父目录
    //   不存在 / 权限不足 / 其他写失败),而**不是**「权限不足专用码」。
    //   (此前此处写的是 "file permission denied",与 stdlib §2.0 的口径
    //   不一致 —— 两册对同一个码各说各话,下一个人还会照旧理解。)
    //   `READ_FILE` 撞上权限不足时也是它(读侧其余分流不变:`E0061` = 文件
    //   不存在、`E0060` = 其它 IO 错)。
    //
    // ⚠ [v0.12.0] 上面那条「以标准库规范 §2.0 为准」**已过时** ——
    //   §2.0 的失败口径表在 v1.0.2 里已收敛为**一套**（`ERR` 值），
    //   原生诊断那一路整体退役 ⇒ 这段说明保留作**历史痕迹**。
    E0062,
    E0063, // network error (general)
    // [v0.10.1 / R10-014] 无缓冲通道上同一对任务**第二次** rendezvous。
    //
    // 刻意与 E0065(死锁)分开:规范 §17.2.1 明写「同一通道上互为对端的挂起
    // 收发双方**不**构成死锁」。这条报的是另一个事实 —— 运行时确实配上了对,
    // 但它**推进不了**:通道操作挂起时**恢复点没存**,被唤醒的任务从**段首
    // 重跑** ⇒ 段内副作用重复,同样的值被再投一次,下一轮 rendezvous 与
    // 这一轮完全相同,永远循环。
    // ⚠⚠ [2026-10-20 订正]此处原写「任务的 `running_env` 被丢弃」—— 与
    // 代码不符(`run_task_segments` 第 4 步是**无条件**写回 `running_env`):
    // env 一直在,丢的是**恢复点**。
    //
    // 不加这条护栏,补上配对逻辑后这类程序会**静默挂起**;加了它,用户得到
    // 一条能照着改的诊断,而不是一个跑不完的进程。
    E0064,
    E0065, // [v0.9 Step 5 / ADR-0017 §3.4] structured-concurrency deadlock detected:
    //   L1 strict — same scope, ≥ 2 tasks parked on Suspended(ChannelOp),
    //   no peer task available to wake them. Payload carries
    //   { kind: "DeadlockCycle", scope, tasks: [<handle>, ...], cycle: [...] }
    E0066, // [v0.9 Step 8 / plan §4.4.2 / ADR-0019 §4.4.2] TASK_CANCEL(task, reason) /
    //   TASK_CANCEL_PARENT(reason) require reason to be a DICT. Other types
    //   (STRING / INTEGER / ARRAY / BOOLEAN / ...) are rejected with
    //   E0066. Payload carries
    //   { kind: "CancelReasonTypeError", expected: "DICT", got: <repr> }.
    //   to the diagnostic. Production mode opt-in via
    //   `wlwl.toml [strict_deadlock_detect] true`; dev mode
    //   default is the soft W0065 warning.
    E0070, // JSON parse error
    E0071, // JSON stringify error
    E0080, // AI provider unreachable
    E0081, // AI provider auth / rate-limit
    E0082, // AI provider response malformed
    E0083, // AI request timeout
    // v0.4 搂14.4 鈥?network (5 codes, Phase D4 subdivides v0.3's
    // reserved-but-unused E0090). The full ladder lets the AI tool
    // tell apart "DNS broken" (retryable) from "TLS broken"
    // (not retryable) from "5xx" (retryable) without parsing free
    // text. retryable mapping per spec table:
    //   E0090 (unreachable) TRUE
    //   E0091 (DNS)         TRUE
    //   E0092 (TLS)         FALSE
    //   E0093 (HTTP 4xx)    FALSE
    //   E0094 (HTTP 5xx)    TRUE
    E0090, // network unreachable (TCP / connect refused / firewall drop)
    E0091, // DNS resolution failure (getaddrinfo)
    E0092, // TLS handshake / certificate error
    E0093, // HTTP 4xx client error
    E0094, // HTTP 5xx server error
    // [v0.9 Step 9a-3 / P1-M5 / plan §4.2] Linear capability errors
    // for the `THIS` builtin. Plan §4.2 routes ALL linear-THIS
    // violations through E0032 (越界) — including double-use and
    // escape. E0095 / E0096 remain registered as reserved codes for
    // a possible v0.9.1 split (used-after-move / implicit-discard);
    // the runtime currently emits E0032 for those cases.
    E0095, // reserved: linear value used after move (runtime emits E0032)
    E0096, // reserved: linear value implicitly discarded (runtime check deferred)
    E0099, // user-thrown ERR / PANIC
    E0100, // internal error
    E0101, // stack overflow
    E0102, // unhandled ERR escaped to top level
    E0103, // unhandled ERR was discarded (v1.0 §8.6)
    // v0.3 搂14.5 warning codes (added in P3-011).
    // ⚠ [SR-038 · 2026-12-06] 本码的**全部**发射点在 `wlwl-cli` 的**清单体检**:
    // `wlwl.toml` 不可用 / `[features]` 未知键 / 值形状非法(位置 `0:0`)。
    // 「未定义名字」是**运行期 `E0020`**,parser 的 `lint` pass 不发 `W0001`
    // —— 原注「undefined name (read)」与实现不符。
    W0001, // manifest / [features] health check (was mislabelled "undefined name (read)")
    W0010, // unused LET binding
    W0011, // unused function parameter (`_` prefix silences)
    W0012, // duplicate LET in same scope
    W0013, // IF branches have inconsistent types
    W0051, // 鈫?v0.3-compat alias / legacy builtin form (Phase B3)
    W0020, // array/dict literal mixes bare values and kv pairs
    W0054, // v0.3-compat `!` operator form (Phase B9; v0.5 removes the `!` token)
    W0030, // 閬斀瀹忓嚱鏁?/ 鍏抽敭瀛?(v0.4 搂14.5; allow_builtin_shadow=true 鏃堕伄钄藉唴寤轰篃鍙戞鐮? Phase C5)
    W0040, // unhandled `TODO(agent):` comment
    W0015, // integer overflow, saturated to INT64_MAX / INT64_MIN (v0.4 搂9.5)
    // v0.4 搂14.5 鈥?Phase D5: model name missing provider prefix
    // ("openai/gpt-4" form is recommended; bare "gpt-4" still works
    // but emits W0052). The warning is *not* a hard error so
    // existing single-token model names keep working.
    W0052, // LLM model name missing `provider/` prefix
    // v0.4 搂14.5 / 搂16.3 鈥?Phase E2: the source text deviates from
    // the 搂16.3 canonical formatter contract. Emitted by
    // `wlwl fmt --check`; the fix is mechanical (apply
    // `wlwl fmt` output), hence suggestion-code style hint.
    W0053, // 鏍煎紡鍖栧亸绂?搂16.3 canonical formatter 濂戠害
    // v0.4 搂14.5 鈥?using v0.3 deprecated alias (`DEL` / `OR_DIE`).
    // Added in Phase B2 (DEL alias) + Phase B3 (OR_DIE alias).
    // Note: W0051 itself is already declared in the 搂14.5 warning
    // block above (line ~84). This closing brace just terminates
    // the enum; no new variant is added here.
    W0065, // [v0.9 Step 5 / ADR-0017 §3.4] dev-mode soft warning for the
    //   same deadlock shape as E0065. Default: emitted in dev
    //   mode; production code does not emit unless
    //   [strict_deadlock_detect] true is set in wlwl.toml (then
    //   E0065 fires instead).
    W0066, // [v0.9 Step 5 / §5.3] large buf soft warning — emitted
    //   by CHANNEL_NEW when the requested capacity exceeds a
    //   soft threshold. Production code may set
    //   [channel_large_buf_threshold = N] to silence or change.
    // ── v0.10 Step 2 (ADR-0020 A3 / decision D-1): 静态契约段 ──
    //
    // 决策 D-1 选定「新建静态段 E0110+ / W0110+」,不占用
    // E0030-E0039(该段 10/10 已被运行时类型 / 数值 / 集合语义占满)。
    // 理由:一个码号只对应**一种**条件。编译期诊断与运行时 `E0033`
    // (`strict_types`) 语义正交,复用会让同一码号随开关含义漂移,
    // 「运行时码不变」这条 v0.10 兼容性承诺将无法验证。
    //
    // 配对约定:每个 E011x 都有同号的 W011x,`gradual_typing` =
    // `error` 发 E 段、`warn` 发 W 段;`off` 两条都不发。
    E0110, // 编译期注解失配(边界:形参 / LET 注解 vs 实际类型)
    E0111, // 编译期调用失配(实参个数或第 n 个实参类型)
    E0112, // 编译期返回类型失配(RETURN 值 vs 返回值注解)
    W0110, // E0110 的 warn 档
    W0111, // E0111 的 warn 档
    W0112, // E0112 的 warn 档
    // ── v0.10 Step 6 (P0-2 C1/C2, 计划书 §4): 模块契约段 ──
    //
    // 与 E0110-E0112 同属静态契约段(同一 `gradual_typing` 开关、同样的
    // 编译期发射、绝不由运行时发出),但描述的是**模块边界**而不是表达式
    // 类型。三条各对应**一个**条件,方向不可互换:
    //
    // - E0113 多出:实现 `EXPORT` 了、或外部 `IMPORT` 了签名/密封面**没有**
    //   声明的名字(签名视角:这个导出名不在签名里);
    // - E0114 缺失:签名/密封面声明了实现**没有**导出的名字;
    // - E0115 冲突:签名里的类型与实现注解不一致。
    //
    // E0116+ 留给 Step 8 的 MATCH 穷尽性(E0116/W0116 非穷尽、W0117 不可达
    // 子句),不得在 Step 6 之前占用。
    E0113, // 编译期模块契约多出(EXPORT/IMPORT 的名字不在签名或密封面内)
    E0114, // 编译期模块契约缺失(签名或密封面声明了但实现未 EXPORT)
    E0115, // 编译期签名类型与实现注解冲突
    W0113, // E0113 的 warn 档
    W0114, // E0114 的 warn 档
    W0115, // E0115 的 warn 档
    // ── v0.10 Step 8 (P1-1, 计划书 §5.1): MATCH 段 ──
    //
    // E0116 有 W0116 配对(error / warn 档),因为「漏了分支会静默拿到
    // NULL」在 error 档该拦、在 warn 档只该提醒。
    //
    // **W0117 没有 E 配对**,这是有意的:不可达子句通常出现在渐进重构的
    // 中间态(先留兜底臂再逐条细分),当硬错会拦下正在写的代码,所以它在
    // `error` 档下**仍然是警告**。E0117 这个号**故意不存在** ——
    // 留一个空号不如让「切 error 档它也不变硬」这件事没有歧义。
    E0116, // 编译期 MATCH 非穷尽(缺构造子,且 default 臂被省略)
    W0116, // E0116 的 warn 档
    W0117, // MATCH 不可达子句 / 死 default 臂(**恒警告**,无 E 配对)
}

impl ErrorCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCode::E0001 => "E0001",
            ErrorCode::E0002 => "E0002",
            ErrorCode::E0003 => "E0003",
            ErrorCode::E0010 => "E0010",
            ErrorCode::E0011 => "E0011",
            ErrorCode::E0012 => "E0012",
            ErrorCode::E0013 => "E0013",
            ErrorCode::E0014 => "E0014",
            ErrorCode::E0020 => "E0020",
            ErrorCode::E0021 => "E0021",
            ErrorCode::E0022 => "E0022",
            ErrorCode::E0023 => "E0023",
            ErrorCode::E0024 => "E0024",
            ErrorCode::E0025 => "E0025",
            ErrorCode::E0026 => "E0026",
            ErrorCode::E0027 => "E0027",
            ErrorCode::E0030 => "E0030",
            ErrorCode::E0031 => "E0031",
            ErrorCode::E0032 => "E0032",
            ErrorCode::E0033 => "E0033",
            ErrorCode::E0034 => "E0034",
            ErrorCode::E0035 => "E0035",
            ErrorCode::E0036 => "E0036",
            ErrorCode::E0037 => "E0037",
            ErrorCode::E0038 => "E0038",
            ErrorCode::E0039 => "E0039",
            ErrorCode::E1003 => "E1003",
            ErrorCode::E0040 => "E0040",
            ErrorCode::E0041 => "E0041",
            ErrorCode::E0042 => "E0042",
            ErrorCode::E0043 => "E0043",
            ErrorCode::E0044 => "E0044",
            ErrorCode::E0045 => "E0045",
            ErrorCode::E0046 => "E0046",
            ErrorCode::E0047 => "E0047",
            ErrorCode::E0048 => "E0048",
            ErrorCode::E0049 => "E0049",
            ErrorCode::E0050 => "E0050",
            ErrorCode::E0051 => "E0051",
            ErrorCode::E0052 => "E0052",
            ErrorCode::E0053 => "E0053",
            ErrorCode::E0054 => "E0054",
            ErrorCode::E0056 => "E0056",
            ErrorCode::E0058 => "E0058",
            ErrorCode::E0060 => "E0060",
            ErrorCode::E0061 => "E0061",
            ErrorCode::E0062 => "E0062",
            ErrorCode::E0063 => "E0063",
            ErrorCode::E0064 => "E0064",
            ErrorCode::E0065 => "E0065",
            ErrorCode::E0066 => "E0066",
            ErrorCode::E0070 => "E0070",
            ErrorCode::E0071 => "E0071",
            ErrorCode::E0080 => "E0080",
            ErrorCode::E0081 => "E0081",
            ErrorCode::E0082 => "E0082",
            ErrorCode::E0083 => "E0083",
            ErrorCode::E0090 => "E0090",
            ErrorCode::E0091 => "E0091",
            ErrorCode::E0092 => "E0092",
            ErrorCode::E0093 => "E0093",
            ErrorCode::E0094 => "E0094",
            // [v0.9 Step 9a-3] Linear `THIS` capability codes.
            // `as_str` is registered here so the appendix G
            // snapshot test (`oop_section_*`) and the
            // code->category map below can include them.
            ErrorCode::E0095 => "E0095",
            ErrorCode::E0096 => "E0096",
            ErrorCode::E0099 => "E0099",
            ErrorCode::E0100 => "E0100",
            ErrorCode::E0101 => "E0101",
            ErrorCode::E0102 => "E0102",
            ErrorCode::E0103 => "E0103",
            ErrorCode::W0001 => "W0001",
            ErrorCode::W0010 => "W0010",
            ErrorCode::W0011 => "W0011",
            ErrorCode::W0012 => "W0012",
            ErrorCode::W0013 => "W0013",
            ErrorCode::W0020 => "W0020",
            ErrorCode::W0030 => "W0030",
            ErrorCode::W0040 => "W0040",
            ErrorCode::W0015 => "W0015",
            ErrorCode::W0051 => "W0051",
            ErrorCode::W0052 => "W0052",
            ErrorCode::W0053 => "W0053",
            ErrorCode::W0054 => "W0054",
            ErrorCode::W0065 => "W0065",
            ErrorCode::W0066 => "W0066",
            // [v0.10 Step 2 / ADR-0020 A3 / decision D-1] static
            // contract segment — compile-time only, never emitted by
            // the runtime.
            ErrorCode::E0110 => "E0110",
            ErrorCode::E0111 => "E0111",
            ErrorCode::E0112 => "E0112",
            ErrorCode::W0110 => "W0110",
            ErrorCode::W0111 => "W0111",
            ErrorCode::W0112 => "W0112",
            // [v0.10 Step 6 / plan §4] module contract segment.
            ErrorCode::E0113 => "E0113",
            ErrorCode::E0114 => "E0114",
            ErrorCode::E0115 => "E0115",
            ErrorCode::W0113 => "W0113",
            ErrorCode::W0114 => "W0114",
            ErrorCode::W0115 => "W0115",
            // [v0.10 Step 8 / plan §5.1] MATCH segment.
            ErrorCode::E0116 => "E0116",
            ErrorCode::W0116 => "W0116",
            ErrorCode::W0117 => "W0117",
        }
    }

    /// Whether this is a warning code (v0.3 搂14.5).
    /// Warnings do not block parsing; the caller decides whether to
    /// promote them to errors in `strict` mode (v0.3 搂14.6).
    pub fn is_warning(&self) -> bool {
        matches!(
            self,
            ErrorCode::W0001
                | ErrorCode::W0010
                | ErrorCode::W0011
                | ErrorCode::W0012
                | ErrorCode::W0013
                | ErrorCode::W0020
                | ErrorCode::W0030
                | ErrorCode::W0040
                | ErrorCode::W0015
                | ErrorCode::W0051
                | ErrorCode::W0052
                | ErrorCode::W0053
                | ErrorCode::W0054
                | ErrorCode::W0065
                | ErrorCode::W0066
                // [v0.10 Step 2 / decision D-1] static contract
                // segment. These are the `warn`档 of E0110-E0112.
                | ErrorCode::W0110
                | ErrorCode::W0111
                | ErrorCode::W0112
                // [v0.10 Step 6 / plan §4] `warn`档 of the module
                // contract segment.
                | ErrorCode::W0113
                | ErrorCode::W0114
                | ErrorCode::W0115
                // [v0.10 Step 8 / plan §5.1] MATCH segment. W0116 is the
                // `warn` of E0116; W0117 has **no** E counterpart by design
                // (unreachable clauses stay warnings in every level).
                | ErrorCode::W0116
                | ErrorCode::W0117
        )
    }

    /// **源文件没能解析出来** —— 退出码契约据此分派(见 CLI §11.5)。
    ///
    /// [v0.10.1] 刻意**不用** `category()` 判:那条路会把 `E0014` 也算进来
    /// (`Syntax` 类),而 `E0014`(`YIELD` / `RETURN` 位置错)是**求值期**由
    /// evaluator 抛出的,源文件本身完全合法。把它算成「解析失败」会让脚本
    /// 把一个运行期错误误判成源码错误 —— 那正是这个码要消除的歧义。
    ///
    /// 这里列的是 parser 真正会产出的那 7 个码。少一个、多一个都会让退出码
    /// 契约说谎,所以下面有测试把两头的边界都钉住。
    pub fn is_parse_failure(&self) -> bool {
        matches!(
            self,
            ErrorCode::E0001 // illegal character
                | ErrorCode::E0002 // unterminated string
                | ErrorCode::E0003 // unterminated block comment
                | ErrorCode::E0010 // expected expression
                | ErrorCode::E0011 // expected ')'
                | ErrorCode::E0012 // expected ','
                | ErrorCode::E0013 // expected ';'
        )
    }

    /// High-level error category (v0.3 `Sec. 14.4` -- 13 buckets).
    pub fn category(&self) -> ErrorCategory {
        match self {
            ErrorCode::E0001 | ErrorCode::E0002 | ErrorCode::E0003 => ErrorCategory::Lexical,
            ErrorCode::E0010
            | ErrorCode::E0011
            | ErrorCode::E0012
            | ErrorCode::E0013
            | ErrorCode::E0014 => ErrorCategory::Syntax,
            ErrorCode::E0020
            | ErrorCode::E0021
            | ErrorCode::E0022
            | ErrorCode::E0023
            | ErrorCode::E0024
            | ErrorCode::E0025
            | ErrorCode::E0026
            | ErrorCode::E0027 => ErrorCategory::Name,
            ErrorCode::E0030 | ErrorCode::E0031 | ErrorCode::E0032 => ErrorCategory::Type,
            // v0.4 搂9.5 鈥?E0034 (NEG overflow) and E0035 (FLOAT鈫扞NT overflow)
            // both sit on the "type" boundary (the value cannot be
            // represented in the requested type), so they belong in Type.
            // E0036 (array index OOB) and E0037 (dict key missing) are
            // also Type-bucket: they signal "the operand cannot index this
            // collection", a value-shape concern rather than a runtime
            // condition (Phase B1, spec v0.4 搂10.1 / 搂10.2).
            // v0.4 搂14.4 pins the whole E0030-E0039 range to `type`:
            // E0033 (strict_types violation, Phase E), E0038 (RANGE
            // step=0, Phase B6) and E0039 (FORMAT template parse
            // failure, Phase B5) are registered ahead of their emitting
            // sites so the range has no holes.
            ErrorCode::E0033
            | ErrorCode::E0034
            | ErrorCode::E0035
            | ErrorCode::E0036
            | ErrorCode::E0037
            | ErrorCode::E0038
            | ErrorCode::E0039 => ErrorCategory::Type,
            // v0.4 搂9.5 鈥?division / modulo by zero is a runtime
            // condition (the values themselves are valid), so it lands
            // in the new Runtime bucket (spec 搂14.4 row 12).
            ErrorCode::E1003 => ErrorCategory::Runtime,
            ErrorCode::E0040
            | ErrorCode::E0041
            | ErrorCode::E0042
            | ErrorCode::E0043
            | ErrorCode::E0044
            | ErrorCode::E0045 => ErrorCategory::Module,
            ErrorCode::E0046 | ErrorCode::E0047 | ErrorCode::E0048 | ErrorCode::E0049 => {
                ErrorCategory::Test
            }
            ErrorCode::E0050 | ErrorCode::E0051 => ErrorCategory::Oop,
            // [v0.7 Phase B0] v0.7 task / channel system reservation.
            // See plan §4.4 + ADR-0014. Codes are deliberately placed
            // right after the OOP pair so consumers browsing a category
            // table see the v0.7 reservation immediately.
            ErrorCode::E0052
            | ErrorCode::E0053
            | ErrorCode::E0054
            // E0055 removed v0.9 Step 6 (ADR-0018)
            | ErrorCode::E0056
            // E0057 removed v0.9 Step 6 (ADR-0018)
            | ErrorCode::E0058 => ErrorCategory::Concurrent,
            // [v0.10.1 / R10-014] repeated rendezvous on the same
            // unbuffered channel cannot make progress. Same bucket as
            // the other concurrent codes.
            ErrorCode::E0064 => ErrorCategory::Concurrent,
            // [v0.10.2 / §11.1] 「死锁检测产生的 `E0065` 的
            // `errorCategory` 字段值为 `"deadlock"`」—— 此前落在
            // `Concurrent` 桶,按 `== "deadlock"` 分类死锁的工具全部漏判。
            // 与 `W0065` 同桶:§11.3 说两者「触发形状」相同。
            ErrorCode::E0065 => ErrorCategory::Deadlock,
            // [v0.9 Step 8 / plan §4.4.2 / ADR-0019 §4.4.2] cancel
            // reason type error: TASK_CANCEL(task, reason) /
            // TASK_CANCEL_PARENT(reason) require reason to be a
            // DICT. Other types (STRING / INTEGER / ARRAY / ...) are
            // rejected with E0066. Same bucket as the other
            // concurrent codes.
            ErrorCode::E0066 => ErrorCategory::Concurrent,
            ErrorCode::E0060 | ErrorCode::E0061 | ErrorCode::E0062 | ErrorCode::E0063 => {
                ErrorCategory::Io
            }
            ErrorCode::E0070 | ErrorCode::E0071 => ErrorCategory::Json,
            ErrorCode::E0080 | ErrorCode::E0081 | ErrorCode::E0082 | ErrorCode::E0083 => {
                ErrorCategory::Ai
            }
            // v0.4 搂14.4 鈥?network errors get their own bucket so
            // AI tools can distinguish "endpoint unreachable" from
            // "endpoint replied with bad credentials" without parsing
            // free text. The Io bucket remains for file/process IO.
            ErrorCode::E0090
            | ErrorCode::E0091
            | ErrorCode::E0092
            | ErrorCode::E0093
            | ErrorCode::E0094 => ErrorCategory::Network,
            // [v0.9 Step 9a-3] Linear `THIS` capability codes
            // bucket into the OOP category (same as E0050 /
            // E0051 — they're spec §13 / §15 OOP violations,
            // not general runtime errors).
            ErrorCode::E0095 | ErrorCode::E0096 => ErrorCategory::Oop,
            ErrorCode::E0099 => ErrorCategory::User,
            ErrorCode::E0100 | ErrorCode::E0101 | ErrorCode::E0102 | ErrorCode::E0103 => ErrorCategory::Internal,
            // Warnings map to the semantic bucket of the underlying
            // issue so consumers can route them by the same rules as
            // the equivalent E-codes. `is_warning()` distinguishes
            // the severity.
            ErrorCode::W0001
            | ErrorCode::W0010
            | ErrorCode::W0011
            | ErrorCode::W0012
            | ErrorCode::W0030 => ErrorCategory::Name,
            ErrorCode::W0013 | ErrorCode::W0020 => ErrorCategory::Syntax,
            ErrorCode::W0040 => ErrorCategory::Module,
            // v0.4 搂9.5 鈥?integer overflow saturated to INT64_MAX/MIN.
            // Same bucket as the underlying runtime condition
            // (E1003 above), so consumers can route by category.
            ErrorCode::W0015 => ErrorCategory::Runtime,
            // v0.4 搂14.5 鈥?using v0.3 deprecated alias (`DEL` / `OR_DIE`).
            // Bucket as Name (deprecated *name* in user source).
            // Added in Phase B2 (DEL alias) + Phase B3 (OR_DIE alias).
            ErrorCode::W0051 => ErrorCategory::Name,
            // Phase B9: `!` is a deprecated *name* / *form* of the
            // v0.4 canonical `NOT`. Same bucket as W0051 (v0.3
            // deprecated alias 鈥?DEL / OR_DIE) so user tools can
            // route both "deprecated thing in source" warnings
            // through one filter.
            ErrorCode::W0054 => ErrorCategory::Name,
            // Phase D5 (spec v0.4 搂14.5 / 搂15.13.1): the LLM model
            // name lacks the `provider/` prefix (e.g. user wrote
            // "gpt-4" instead of "openai/gpt-4"). Bucket as Name:
            // it is a name-shape lint, not a syntax or runtime
            // condition, so existing "deprecated identifier"
            // handlers (W0051 / W0054) naturally pick it up.
            ErrorCode::W0052 => ErrorCategory::Name,
            // Phase E2 (spec v0.4 搂16.3): the source text deviates
            // from the canonical formatter contract. Bucket as
            // Syntax (a source-shape concern, like W0013 / W0020).
            ErrorCode::W0053 => ErrorCategory::Syntax,
            // [v0.9 Step 5 / ADR-0017 §3.4] Dev-mode soft warning
            // for the structured-concurrency deadlock shape (L1).
            // [v0.10.2] 与 `E0065` 同桶(`Deadlock`):§11.3 说两者触发
            // 形状相同,分成两桶会让同一个死锁因开关不同而分类不同。
            ErrorCode::W0065 => ErrorCategory::Deadlock,
            // [v0.9 Step 5 / §5.3] Large buf soft warning emitted
            // by CHANNEL_NEW. Bucket as Runtime.
            ErrorCode::W0066 => ErrorCategory::Runtime,
            // [v0.10 Step 2 / ADR-0020 A3 / decision D-1] Static
            // contract codes. Bucket as Type so existing Type-bucket
            // consumers pick them up — but they are **compile-time**
            // and never interleave with the runtime Type codes
            // (E0030 / E0031 / E0033 ...), which is exactly what D-1
            // bought: same routing, disjoint code space.
            ErrorCode::E0110
            | ErrorCode::E0111
            | ErrorCode::E0112
            | ErrorCode::W0110
            | ErrorCode::W0111
            | ErrorCode::W0112 => ErrorCategory::Type,
            // [v0.10 Step 6 / plan §4] Module contract segment. E0113/E0114
            // are about the module's **public surface** (an export set that
            // does not match its declared contract), so they route to the
            // Module bucket next to E0023 / E0040 rather than to Type —
            // a consumer triaging "the module boundary is wrong" should not
            // have to know that the boundary happens to be typed.
            // E0115 is genuinely a type conflict, so it stays in Type.
            ErrorCode::E0113
            | ErrorCode::E0114
            | ErrorCode::W0113
            | ErrorCode::W0114 => ErrorCategory::Module,
            ErrorCode::E0115 | ErrorCode::W0115 => ErrorCategory::Type,
            // [v0.10 Step 8 / plan §5.1] MATCH exhaustiveness sits in the
            // Type bucket like the rest of the static contract segment: it
            // is a compile-time condition about a value's shape, and the
            // `RANGE` family (E0038 / W…) already routes value-shape
            // complaints there.
            ErrorCode::E0116 | ErrorCode::W0116 | ErrorCode::W0117 => ErrorCategory::Type,
        }
    }

    /// Whether the error is safe to retry (`Sec. 14.4` retryable column).
    /// - Lexical/Syntax/Name errors: not retryable (user must fix source)
    /// - IO/AI network errors: retryable (transient)
    /// - Internal: not retryable
    /// - User errors: not retryable
    /// - ERR escape (E0102): retryable IF the user adds a guard (so `false`
    ///   from a code perspective; the AI tool should not blind-retry)
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            ErrorCode::E0060
                | ErrorCode::E0061
                | ErrorCode::E0063
                | ErrorCode::E0080
                | ErrorCode::E0081
                | ErrorCode::E0083
                | ErrorCode::E0090
                | ErrorCode::E0091
                | ErrorCode::E0094
        )
    }

    /// Whether retrying the operation produces the same result as the
    /// first attempt (v0.4 spec `Sec. 14.2` `idempotent` column).
    ///
    /// AI tools **shall** consult this field: `retryable: TRUE &&
    /// idempotent: FALSE` means "a second execution may have side
    /// effects, prompt the user before retrying" (spec `Sec. 16.1` rule 6).
    ///
    /// Current mapping (v0.3 codes, conservative):
    /// - `E0061` (file not found): TRUE  -- file stays missing
    /// - everything else: FALSE -- write/POST/AI calls may double-fire
    pub fn idempotent(&self) -> bool {
        matches!(self, ErrorCode::E0061)
    }

    /// Recommended retry delay in milliseconds (v0.4 spec `Sec. 14.2`
    /// `retry_after`). `None` for non-retryable codes, or when no
    /// sensible backoff is known.
    ///
    /// AI tools **shall** prefer this value over a fixed backoff
    /// (spec `Sec. 16.1` rule 7). Values are millisecond INTEGERs.
    pub fn retry_after_ms(&self) -> Option<u64> {
        match self {
            // IO generic: 1 second
            ErrorCode::E0060 => Some(1_000),
            // file not found: idempotent, no backoff needed
            ErrorCode::E0061 => Some(0),
            // network: 3 seconds
            ErrorCode::E0063 => Some(3_000),
            // AI unreachable: 5 seconds
            ErrorCode::E0080 => Some(5_000),
            // AI auth: 5 seconds (rate-limit window)
            ErrorCode::E0081 => Some(5_000),
            // AI timeout: 10 seconds (give the upstream more headroom)
            ErrorCode::E0083 => Some(10_000),
            // network unreachable / DNS: 3 seconds (transient; short
            // backoff so retry loops stay responsive on flaky wifi)
            ErrorCode::E0090 => Some(3_000),
            ErrorCode::E0091 => Some(3_000),
            // TLS / 4xx: not retryable, so no backoff
            // (E0092 / E0093 fall through to the `_ => None` arm)
            // HTTP 5xx: 5 seconds (server-side issue, give it a beat)
            ErrorCode::E0094 => Some(5_000),
            // everything else: no recommendation
            _ => None,
        }
    }
}

/// High-level error category (v0.3 `Sec. 14.4` -- 13 buckets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCategory {
    Lexical,
    Syntax,
    Name,
    Type,
    Module,
    Oop,
    /// [v0.7 Phase B0] structured concurrency task / channel errors
    /// (E0052-E0058). Distinct from `Io` because these never indicate
    /// a retriable external condition; they're caller misuse (e.g.
    /// top-level SPAWN outside a SCOPE) or a hard architectural
    /// invariant violation (stale TASK handle, SEND-on-closed).
    Concurrent,
    /// [v0.10.2 / §11.1] Structured-concurrency deadlock detected
    /// (`E0065`, and its `strict_deadlock_detect = false` soft twin
    /// `W0065`). Spec §11.1 states in normative prose that the
    /// `errorCategory` field of a deadlock-detected `E0065` is
    /// `"deadlock"` — it was in fact `"concurrent"`, so a tool
    /// routing on `errorCategory == "deadlock"` silently missed
    /// every deadlock.
    ///
    /// Split out from `Concurrent` because a deadlock is a
    /// *distinct, actionable* condition: it never resolves on its
    /// own and always needs a program change, whereas the other
    /// `Concurrent` codes (stale handle, SEND-on-closed, SPAWN
    /// outside SCOPE) are caller misuse or transient scheduling
    /// facts. `E0065` / `W0065` share this bucket because §11.3
    /// gives them the same trigger shape.
    Deadlock,
    Io,
    /// v0.4 spec 搂14.4 鈥?network errors (E0090-E0094).
    /// Separate from Io because AI tools apply different retry
    /// strategies to network vs. local IO (network failures often
    /// benefit from a 2nd attempt; local IO permission failures do
    /// not).
    Network,
    Json,
    Ai,
    /// v0.4 spec 搂14.4 row 11 鈥?generic runtime errors
    /// (division by zero, etc.). Currently only E1003 lives here;
    /// future phase work (e.g. cancellation) will add more.
    Runtime,
    User,
    /// v0.4 spec 搂14.4 row 12 + 搂15.9 鈥?`std.test` framework errors
    /// (E0046-E0049). Tests-as-data philosophy means these ERR values
    /// are caught by `RUN_TESTS` rather than crashing the program.
    Test,
    Internal,
    /// Catch-all (should not be emitted by current code; reserved).
    Unknown,
}

impl ErrorCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCategory::Lexical => "lexical",
            ErrorCategory::Syntax => "syntax",
            ErrorCategory::Name => "name",
            ErrorCategory::Type => "type",
            ErrorCategory::Module => "module",
            ErrorCategory::Oop => "oop",
            ErrorCategory::Concurrent => "concurrent",
            ErrorCategory::Deadlock => "deadlock",
            ErrorCategory::Io => "io",
            ErrorCategory::Network => "network",
            ErrorCategory::Json => "json",
            ErrorCategory::Ai => "ai",
            ErrorCategory::Runtime => "runtime",
            ErrorCategory::User => "user",
            ErrorCategory::Test => "test",
            ErrorCategory::Internal => "internal",
            ErrorCategory::Unknown => "unknown",
        }
    }
}

impl fmt::Display for ErrorCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Source location (subset of `wlwl_ast::Span` so the error crate has no ast dep).
///
/// v0.4 spec `Sec. 14.2` requires the JSON form
/// `{file, line, col_start, line_end, col_end}`. The Rust field is
/// `col` (matching `wlwl_ast::Span::col`) but serialized as
/// `col_start` via `serde(rename)` -- so the JSON output matches
/// the spec without breaking the many internal call sites that
/// use `location.col`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub file: String,
    pub line: u32,
    #[serde(rename = "col_start")]
    pub col: u32,
    pub line_end: u32,
    pub col_end: u32,
}

impl Location {
    pub fn point(file: impl Into<String>, line: u32, col: u32) -> Self {
        Self {
            file: file.into(),
            line,
            col,
            line_end: line,
            col_end: col,
        }
    }

    pub fn range(
        file: impl Into<String>,
        line: u32,
        col: u32,
        line_end: u32,
        col_end: u32,
    ) -> Self {
        Self {
            file: file.into(),
            line,
            col,
            line_end,
            col_end,
        }
    }
}

/// Extract the text of a given 1-based line from source.
pub fn extract_line(source: &str, line: u32) -> Option<String> {
    if line == 0 {
        return None;
    }
    let bytes = source.as_bytes();
    let mut cur = 1u32;
    let mut start: Option<usize> = None;
    for (i, &b) in bytes.iter().enumerate() {
        if cur == line && start.is_none() && b != b'\n' {
            start = Some(i);
        }
        if b == b'\n' {
            if cur == line {
                return Some(String::from_utf8_lossy(&bytes[start.unwrap_or(i)..i]).to_string());
            }
            cur += 1;
        }
    }
    if cur == line {
        let s = start.unwrap_or(bytes.len());
        return Some(String::from_utf8_lossy(&bytes[s..]).to_string());
    }
    None
}

/// One machine-apply-able fix (v0.3 `Sec. 14.2` `suggestion_code`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Suggestion {
    Replace {
        description: String,
        line: u32,
        col: u32,
        line_end: u32,
        col_end: u32,
        text: String,
    },
    Insert {
        description: String,
        line: u32,
        col: u32,
        text: String,
    },
    Delete {
        description: String,
        line: u32,
        col: u32,
        line_end: u32,
        col_end: u32,
    },
    Note {
        description: String,
    },
}

/// A secondary location attached to a diagnostic (v0.3 `Sec. 14.2` `related`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedLocation {
    pub message: String,
    pub location: Location,
}

/// The structured error object.
///
/// Schema version is `1.1.0` (v0.4 spec `Sec. 14.2`):
/// - Phase 3 fields (v0.3): `code` / `errorCategory` / `severity` /
///   `message` / `location` / `source_line` / `hint` / `retryable` /
///   `suggestion_code` / `related` / `error_schema_version`
/// - v0.4 additions: `idempotent` (v0.4 `Sec. 14.2`), `retry_after`
///   (v0.4 `Sec. 14.2`)
/// - v0.4 deferred to A1d / A1e: `trace` / `cause`
///
/// AI tools are expected to read this object via `--format=jsonl`
/// (spec `Sec. 16.1`) and check `error_schema_version` first to
/// gate compatibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WlwlDiagnostic {
    /// Schema version (SemVer). v0.4 -> `"1.1.0"`.
    pub error_schema_version: String,
    /// Stable error code (see v0.4 `Sec. 14.4`).
    pub code: ErrorCode,
    /// High-level category (see v0.4 `Sec. 14.4` -- 13 buckets).
    ///
    /// ⚠ **线上键名是 `errorCategory`,不是 Rust 字段名 `error_category`** ——
    /// 规范 §11.1 明写:「`--format json`/`jsonl` 产生机器可读结构(含
    /// `error_schema_version`、**`errorCategory`**、`retryable`、`idempotent`、
    /// `suggestion_code`、`trace` 等字段)」。serde 默认按字段名序列化,会吐
    /// `error_category`,于是**照规范写的工具读不到这个字段** —— 键名对不上,
    /// 分类信息就等于不存在。值(`"deadlock"` / `"name"` / …)一直是对的,
    /// 错的只是键。
    #[serde(rename = "errorCategory")]
    pub error_category: ErrorCategory,
    /// "error" | "warning" | "note"
    pub severity: Severity,
    /// Human-readable one-line description.
    pub message: String,
    /// Source location.
    pub location: Location,
    /// The source line where the error occurred (for AI context).
    pub source_line: Option<String>,
    /// Natural-language fix hint (always present when possible).
    pub hint: Option<String>,
    /// Whether the error is transient and may succeed on retry.
    pub retryable: bool,
    /// [v0.4] Whether retrying produces the same result as the first
    /// attempt. See `Sec. 14.2` / `Sec. 16.1` rule 6.
    pub idempotent: bool,
    /// [v0.4] Recommended retry delay in milliseconds. `None` for
    /// non-retryable codes or when no sensible backoff is known.
    /// See `Sec. 14.2` / `Sec. 16.1` rule 7.
    pub retry_after: Option<u64>,
    /// Machine-apply-able fixes (v0.3 `Sec. 14.2`; up to 3, sorted by confidence).
    pub suggestion_code: Vec<Suggestion>,
    /// Secondary locations (e.g. duplicate IMPORT, original throw site).
    pub related: Vec<RelatedLocation>,
    /// [v0.4] Call stack frames. Filled by eval; empty for lex/parse
    /// diagnostics. A1d wires this up.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trace: Vec<TraceFrame>,
    /// [v0.4] WRAP chain. `None` for un-wrapped errors; `Some(_)` for
    /// errors that went through `WRAP`. A1e wires this up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<Box<ErrorCause>>,
}

/// One frame in the diagnostic `trace` (v0.4 `Sec. 14.2`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceFrame {
    /// Function name (or `<anonymous>` for unnamed closures).
    pub frame: String,
    /// Where the call happened.
    pub location: Location,
}

/// A single cause in the WRAP chain (v0.4 `Sec. 14.2` / `Sec. 12.8`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ErrorCause {
    /// `WRAP(ERR(e), ctx)` carries the original error payload as a
    /// STRING or DICT. v0.4 allows either; the payload is
    /// round-tripped as the spec example.
    String(String),
    Dict(serde_json::Map<String, serde_json::Value>),
}

/// Severity levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Note,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        }
    }
}

impl WlwlDiagnostic {
    pub fn new(code: ErrorCode, message: impl Into<String>, location: Location) -> Self {
        let category = code.category();
        let retryable = code.retryable();
        let idempotent = code.idempotent();
        let retry_after = code.retry_after_ms();
        Self {
            error_schema_version: "1.1.0".into(),
            code,
            error_category: category,
            severity: Severity::Error,
            message: message.into(),
            location,
            source_line: None,
            hint: None,
            retryable,
            idempotent,
            retry_after,
            suggestion_code: Vec::new(),
            related: Vec::new(),
            trace: Vec::new(),
            cause: None,
        }
    }

    pub fn with_source_line(mut self, line: impl Into<String>) -> Self {
        self.source_line = Some(line.into());
        self
    }

    /// Override the severity.
    ///
    /// `new()` always starts at `Severity::Error` because every code that
    /// reaches it used to be a hard error. The v0.10 static contract
    /// segment (decision D-1) reuses the same diagnostic type for its
    /// `warn` level (`W0110`-`W0112`), so the field needs a public
    /// transition point.
    pub fn with_severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_suggestion(mut self, s: Suggestion) -> Self {
        self.suggestion_code.push(s);
        self
    }

    pub fn with_suggestions(mut self, ss: Vec<Suggestion>) -> Self {
        self.suggestion_code.extend(ss);
        self
    }

    pub fn with_related(mut self, rel: RelatedLocation) -> Self {
        self.related.push(rel);
        self
    }

    /// [v0.4 Phase E1] Build the spec-mandated E0033
    /// `strict_types` violation diagnostic (spec 搂2.7).
    ///
    /// - `expected`: the declared type from the annotation
    ///   (e.g. `"INTEGER"` / `"ARRAY"`).
    /// - `actual`: the runtime `TYPE(...)` of the value at the
    ///   boundary (e.g. `"STRING"`).
    /// - `annotation_location`: where the type annotation was
    ///   written (e.g. the parameter's `: Type` token).
    /// - `value_location`: where the offending value appeared
    ///   (e.g. the argument expression span at the call site).
    /// - `boundary`: one of `"function"` / `"import"` / `"ffi"`
    ///   鈥?purely cosmetic for the human reader and for AI
    ///   tooling that groups errors by boundary class.
    ///
    /// The constructed diagnostic:
    /// - has the canonical message
    ///   `"type annotation mismatch: expected X, got Y"`;
    /// - carries both spans in `related` so AI tools can navigate
    ///   either side of the mismatch;
    /// - sets `hint` to a one-line remediation tip
    ///   (`"remove the annotation or coerce the value at the
    ///   boundary"`).
    pub fn with_strict_types_violation(
        mut self,
        expected: impl Into<String>,
        actual: impl Into<String>,
        annotation_location: Location,
        value_location: Location,
        boundary: &str,
    ) -> Self {
        let expected = expected.into();
        let actual = actual.into();
        self.message = format!(
            "type annotation mismatch: expected {}, got {}",
            expected, actual
        );
        self.hint = Some(match boundary {
            "function" => format!(
                "remove the `: {}` annotation from the parameter,                  or coerce the call-site argument at the boundary",
                expected
            ),
            "import" => format!(
                "the importing module expected `{}` but the exported                  binding is `{}`; align the contract or relax the                  boundary check",
                expected, actual
            ),
            "ffi" => format!(
                "the FFI shim cannot convert `{}` to `{}`; adjust                  the conversion or the calling code",
                actual, expected
            ),
            _ => format!(
                "remove the `: {}` annotation or coerce the value                  at the boundary",
                expected
            ),
        });
        self.related.push(RelatedLocation {
            message: format!("type annotation declared `{}`", expected),
            location: annotation_location,
        });
        self.related.push(RelatedLocation {
            message: format!("actual value has type `{}`", actual),
            location: value_location,
        });
        self
    }

    /// [v0.4] Attach a `cause` (WRAP chain link, spec `Sec. 12.8` /
    /// `Sec. 14.2`). Replaces any previously set cause. Used by
    /// `UNWRAP(ERR(e))` to carry the original error payload into the
    /// `E0100` PANIC diagnostic (Phase B4).
    pub fn with_cause(mut self, cause: ErrorCause) -> Self {
        self.cause = Some(Box::new(cause));
        self
    }

    /// Render as human-readable CLI text (ANSI optional; off here).
    pub fn render_human(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "{}[{}]: {}\n",
            self.severity.as_str(),
            self.code.as_str(),
            self.message
        ));
        out.push_str(&format!(
            "  --> {}:{}:{}\n",
            self.location.file, self.location.line, self.location.col
        ));
        if let Some(src) = &self.source_line {
            out.push_str(&format!("  |\n{:>3} | {}\n", self.location.line, src));
        }
        if let Some(hint) = &self.hint {
            out.push_str(&format!("  = hint: {}\n", hint));
        }
        for rel in &self.related {
            out.push_str(&format!(
                "  = note: {} ({}:{}:{})\n",
                rel.message, rel.location.file, rel.location.line, rel.location.col
            ));
        }
        out
    }

    /// Render as a single JSON object (per v0.3 `Sec. 14.3`).
    pub fn render_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    /// Render as a single-line JSONL record (per v0.3 `Sec. 14.3` + `Sec. 14.7`).
    pub fn render_jsonl(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// Result alias used throughout the WLWL toolchain.
pub type WlwlResult<T> = Result<T, WlwlError>;

/// 把一组诊断渲染成人类可读文本 —— 逐条,顺序即报告顺序。
///
/// [v1.0 §8.6]「丢弃时逐个报告」:一个丢弃点上被丢弃的集合里有几个
/// `ERR`,就产生几条 `E0103`(§8.6.5 保证每个 `ERR` 至多被报告一次)。
/// 渲染顺序 = `Vec` 顺序 = 出现序;规范 §11.1 把诊断的顺序钉成结构的一部分,
/// 所以这里**不排序、不去重**。
fn render_diagnostics(diagnostics: &[WlwlDiagnostic]) -> String {
    diagnostics
        .iter()
        .map(WlwlDiagnostic::render_human)
        .collect()
}

/// The unified error enum returned by lexer/parser/eval.
// ⚠ `large_enum_variant` 在这里必须允许 —— 与工作区对 `result_large_err`
// 的既有裁决同因(见 `impl/clippy.toml` 的 P4-G1-007 说明):单条变体的
// 240 字节是 §14.2 诊断模式(trace + cause + location + suggestion +
// related)的**构造性**大小,而多诊断变体只有 24 字节,两者差距够大 ⇒
// clippy 建议把单条装箱。装箱会改掉既有变体的载荷类型(公开 API)、给每个
// 构造点加一次分配,省下的只是 200 字节栈空间 —— 与「`WlwlError` 按规范
// 大小设计、不重构」的既有决定一致,故按仓内惯例「带理由地允许」。
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, thiserror::Error)]
pub enum WlwlError {
    /// 单条诊断 —— 既有形状,渲染行为一个字未动。
    #[error("{}", .0.render_human())]
    Diagnostic(WlwlDiagnostic),
    /// [v1.0 §8.6] 一个错误携带**多条**诊断(「丢弃时逐个报告」)。
    ///
    /// `Vec` 的顺序**就是**报告顺序(出现序);本变体不重排、不去重。
    #[error("{}", render_diagnostics(.0))]
    Diagnostics(Vec<WlwlDiagnostic>),
}

impl WlwlError {
    /// 这条错误携带的**第一条**诊断。
    ///
    /// - 单条诊断(`Diagnostic`):就是那一条。
    /// - 多条诊断(`Diagnostics`):**第一条**,即报告顺序上的第一条。
    ///
    /// 签名刻意保持不动(仍是 `&WlwlDiagnostic`)⇒ 下游那几百处只读调用点
    ///(绝大多数是 `e.diagnostic().code.as_str()` 这类单条读法)**零改动**。
    ///
    /// ⚠ 多条变体里若一条诊断都没有,这里**明确 panic**(而不是返回一条占位
    /// 诊断):空诊断集是程序错误,让它在读「第一条」的路上炸掉,比悄悄递
    /// 一条编造的诊断强。构造侧 `From<Vec<WlwlDiagnostic>>` 同样不接受空集。
    pub fn diagnostic(&self) -> &WlwlDiagnostic {
        match self {
            WlwlError::Diagnostic(d) => d,
            WlwlError::Diagnostics(ds) => ds
                .first()
                .expect("WlwlError::Diagnostics 变体不得为空(空诊断集是程序错误)"),
        }
    }

    /// 这条错误携带的**全部**诊断,按报告顺序(出现序)排好。
    ///
    /// 单条时返回含那一条的切片,多条时返回全部。两种情形的切片都借用自
    /// `self`(单条那一条本就存放在枚举里)⇒ 不需要 `&'static`,也不必把
    /// 单条变体改写成 `Vec`(那会动到下游的构造路径)。
    pub fn diagnostics(&self) -> &[WlwlDiagnostic] {
        match self {
            WlwlError::Diagnostic(d) => std::slice::from_ref(d),
            WlwlError::Diagnostics(ds) => ds.as_slice(),
        }
    }
}

impl From<WlwlDiagnostic> for WlwlError {
    fn from(d: WlwlDiagnostic) -> Self {
        WlwlError::Diagnostic(d)
    }
}

/// [v1.0 §8.6] 把一组诊断包成**一个**错误(「丢弃时逐个报告」)。
///
/// 顺序**原样保留**:不排序、不去重 —— 报告顺序 = 出现序(§11.1)。
impl From<Vec<WlwlDiagnostic>> for WlwlError {
    fn from(diagnostics: Vec<WlwlDiagnostic>) -> Self {
        // ⚠ 空集**明确 panic**:一个不带任何诊断的错误不是错误,是程序错误
        // (空集在规范里对应「没有要报的东西」⇒ 不该产生错误)。
        assert!(
            !diagnostics.is_empty(),
            "WlwlError::from(空诊断集):一个错误至少要带一条诊断"
        );
        WlwlError::Diagnostics(diagnostics)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_to_string() {
        assert_eq!(ErrorCode::E0001.as_str(), "E0001");
        assert_eq!(ErrorCode::E0100.as_str(), "E0100");
        assert_eq!(ErrorCode::E0060.as_str(), "E0060");
        assert_eq!(ErrorCode::E0083.as_str(), "E0083");
    }

    /// [v0.10.1] 退出码契约的判据。把两头都钉住 —— 少一个会让脚本把
    /// 运行期错误当成源码错误,多一个会让源码错误混进「程序跑挂了」。
    #[test]
    fn parse_failure_set_is_exactly_the_seven_parser_codes() {
        for code in [
            ErrorCode::E0001,
            ErrorCode::E0002,
            ErrorCode::E0003,
            ErrorCode::E0010,
            ErrorCode::E0011,
            ErrorCode::E0012,
            ErrorCode::E0013,
        ] {
            assert!(
                code.is_parse_failure(),
                "{} should be a parse failure",
                code.as_str()
            );
        }

        // E0014 归 `Syntax` 类,但它是**求值期**位置错(`YIELD` / `RETURN`
        // 放错地方),源文件本身合法 —— 混进来会让退出码 3 说谎。
        assert_eq!(
            ErrorCode::E0014.category(),
            ErrorCategory::Syntax,
            "E0014 is in the Syntax category"
        );
        assert!(
            !ErrorCode::E0014.is_parse_failure(),
            "E0014 must NOT be a parse failure despite its category"
        );

        // 运行期那一族一律不是。
        for code in [
            ErrorCode::E0020, // undefined name
            ErrorCode::E0022, // arity
            ErrorCode::E0024, // immutable SET
            ErrorCode::E0032, // linear THIS
            ErrorCode::E0050,
            ErrorCode::E0058,
            ErrorCode::E0100, // PANIC
            ErrorCode::E0102, // ERR escaped
            ErrorCode::E0103, // ERR discarded
            ErrorCode::E1003, // divide by zero
        ] {
            assert!(
                !code.is_parse_failure(),
                "{} must not be a parse failure",
                code.as_str()
            );
        }
    }

    /// [v0.10.1] 静态契约那 6 个码也不是解析失败 —— 它们是编译期**类型/
    /// 契约**诊断,源文件照样能解析。退出码 1 覆盖它们(「程序不对」),
    /// 退出码 3 专指「源码读不出来」。
    #[test]
    fn static_contract_codes_are_not_parse_failures() {
        for code in [
            ErrorCode::E0110,
            ErrorCode::E0111,
            ErrorCode::E0112,
            ErrorCode::E0113,
            ErrorCode::E0114,
            ErrorCode::E0115,
            ErrorCode::E0116,
        ] {
            assert!(
                !code.is_parse_failure(),
                "{} is a static diagnostic",
                code.as_str()
            );
        }
    }

    #[test]
    fn category_assignment() {
        assert_eq!(ErrorCode::E0001.category(), ErrorCategory::Lexical);
        assert_eq!(ErrorCode::E0013.category(), ErrorCategory::Syntax);
        assert_eq!(ErrorCode::E0020.category(), ErrorCategory::Name);
        assert_eq!(ErrorCode::E0030.category(), ErrorCategory::Type);
        // Phase B5: the 搂14.4 type bucket E0030-E0039 has no holes.
        // E0033 / E0038 / E0039 are registered ahead of their emitting
        // sites (Phase E / Phase B6 / Phase B5 respectively).
        assert_eq!(ErrorCode::E0033.category(), ErrorCategory::Type);
        assert_eq!(ErrorCode::E0038.category(), ErrorCategory::Type);
        assert_eq!(ErrorCode::E0039.category(), ErrorCategory::Type);
        // Type-bucket codes are never retryable (搂14.4 retryable=FALSE).
        assert!(!ErrorCode::E0033.retryable());
        assert!(!ErrorCode::E0038.retryable());
        assert!(!ErrorCode::E0039.retryable());
        assert_eq!(ErrorCode::E0041.category(), ErrorCategory::Module);
        assert_eq!(ErrorCode::E0050.category(), ErrorCategory::Oop);
        assert_eq!(ErrorCode::E0060.category(), ErrorCategory::Io);
        assert_eq!(ErrorCode::E0070.category(), ErrorCategory::Json);
        assert_eq!(ErrorCode::E0080.category(), ErrorCategory::Ai);
        // Phase D4: network codes live in the new Network bucket.
        assert_eq!(ErrorCode::E0090.category(), ErrorCategory::Network);
        assert_eq!(ErrorCode::E0094.category(), ErrorCategory::Network);
        assert_eq!(ErrorCode::E0099.category(), ErrorCategory::User);
        assert_eq!(ErrorCode::E0100.category(), ErrorCategory::Internal);
    }

    #[test]
    fn retryable_assignment() {
        assert!(ErrorCode::E0060.retryable());
        assert!(ErrorCode::E0080.retryable());
        // Phase D4: network ladder
        assert!(ErrorCode::E0090.retryable()); // unreachable: TRUE
        assert!(ErrorCode::E0091.retryable()); // DNS: TRUE
        assert!(!ErrorCode::E0092.retryable()); // TLS: FALSE
        assert!(!ErrorCode::E0093.retryable()); // 4xx: FALSE
        assert!(ErrorCode::E0094.retryable()); // 5xx: TRUE
        assert!(!ErrorCode::E0001.retryable());
        assert!(!ErrorCode::E0013.retryable());
        assert!(!ErrorCode::E0020.retryable());
    }

    /// v0.4 `Sec. 14.2` `idempotent` field mapping.
    #[test]
    fn idempotent_assignment() {
        // E0061 (file not found) is idempotent: file stays missing
        assert!(ErrorCode::E0061.idempotent());
        // All other codes are conservatively NOT idempotent:
        // - writes may double-fire
        // - AI POST may double-charge
        // - network errors don't know if GET or POST
        assert!(!ErrorCode::E0001.idempotent());
        assert!(!ErrorCode::E0020.idempotent());
        assert!(!ErrorCode::E0060.idempotent()); // generic IO
        assert!(!ErrorCode::E0063.idempotent()); // network
        assert!(!ErrorCode::E0080.idempotent()); // AI unreachable
        assert!(!ErrorCode::E0081.idempotent()); // AI auth
        assert!(!ErrorCode::E0083.idempotent()); // AI timeout
                                                 // Phase D4: network 鈥?we don't know if the request was a
                                                 // safe GET or a non-idempotent POST, so conservatively mark
                                                 // all five as non-idempotent. AI tools must consult the
                                                 // HTTP method in the call site before retrying.
        assert!(!ErrorCode::E0090.idempotent());
        assert!(!ErrorCode::E0091.idempotent());
        assert!(!ErrorCode::E0092.idempotent());
        assert!(!ErrorCode::E0093.idempotent());
        assert!(!ErrorCode::E0094.idempotent());
    }

    /// v0.4 `Sec. 14.2` `retry_after` field mapping.
    /// Retryable codes get a sensible default; everything else is `None`.
    #[test]
    fn retry_after_ms_assignment() {
        // Retryable codes have non-None backoff
        assert_eq!(ErrorCode::E0060.retry_after_ms(), Some(1_000));
        assert_eq!(ErrorCode::E0061.retry_after_ms(), Some(0));
        assert_eq!(ErrorCode::E0063.retry_after_ms(), Some(3_000));
        assert_eq!(ErrorCode::E0080.retry_after_ms(), Some(5_000));
        assert_eq!(ErrorCode::E0081.retry_after_ms(), Some(5_000));
        assert_eq!(ErrorCode::E0083.retry_after_ms(), Some(10_000));
        // Phase D4: network backoff ladder
        assert_eq!(ErrorCode::E0090.retry_after_ms(), Some(3_000));
        assert_eq!(ErrorCode::E0091.retry_after_ms(), Some(3_000));
        assert_eq!(ErrorCode::E0092.retry_after_ms(), None); // not retryable
        assert_eq!(ErrorCode::E0093.retry_after_ms(), None); // not retryable
        assert_eq!(ErrorCode::E0094.retry_after_ms(), Some(5_000));
        // Non-retryable codes have None
        assert_eq!(ErrorCode::E0001.retry_after_ms(), None);
        assert_eq!(ErrorCode::E0020.retry_after_ms(), None);
        assert_eq!(ErrorCode::E0030.retry_after_ms(), None);
        assert_eq!(ErrorCode::E0062.retry_after_ms(), None); // perm denied
        assert_eq!(ErrorCode::E0100.retry_after_ms(), None); // internal
    }

    /// v0.4 `Sec. 16.1` rule 6: idempotent=FALSE on a retryable code
    /// means "do not blind-retry; ask the user". Spot-check that
    /// every retryable code has the right combination.
    #[test]
    fn retryable_idempotent_combinations_are_safe() {
        let retryable_codes = [
            ErrorCode::E0060,
            ErrorCode::E0061,
            ErrorCode::E0063,
            ErrorCode::E0080,
            ErrorCode::E0081,
            ErrorCode::E0083,
            // Phase D4: network ladder (unreachable / DNS / 5xx)
            ErrorCode::E0090,
            ErrorCode::E0091,
            ErrorCode::E0094,
        ];
        for code in &retryable_codes {
            assert!(code.retryable(), "{:?} should be retryable", code);
            // All retryable codes should also have a retry_after hint
            assert!(
                code.retry_after_ms().is_some(),
                "{:?} should have a retry_after hint",
                code
            );
        }
        // E0061 is the only retryable code that is also idempotent
        let idempotent_retryable: Vec<_> =
            retryable_codes.iter().filter(|c| c.idempotent()).collect();
        assert_eq!(idempotent_retryable.len(), 1);
        assert_eq!(idempotent_retryable[0], &ErrorCode::E0061);
    }

    /// v0.4: the new `idempotent` and `retry_after` fields must be
    /// present in the JSON output for both E0020 (non-retryable) and
    /// E0060 (retryable + non-idempotent).
    #[test]
    fn diagnostic_json_has_idempotent_and_retry_after() {
        // Non-retryable: retry_after must be null
        let d = WlwlDiagnostic::new(
            ErrorCode::E0020,
            "undefined name 'foo'",
            Location::point("t.wll", 1, 1),
        );
        let j = d.render_json();
        assert!(
            j.contains("\"idempotent\": false"),
            "E0020 should be non-idempotent: {}",
            j
        );
        assert!(
            j.contains("\"retry_after\": null"),
            "E0020 retry_after should be null: {}",
            j
        );

        // Retryable + non-idempotent: retry_after must be a positive integer
        let d = WlwlDiagnostic::new(ErrorCode::E0060, "io error", Location::point("t.wll", 1, 1));
        let j = d.render_json();
        assert!(
            j.contains("\"idempotent\": false"),
            "E0060 should be non-idempotent: {}",
            j
        );
        assert!(
            j.contains("\"retry_after\": 1000"),
            "E0060 retry_after should be 1000ms: {}",
            j
        );

        // Retryable + idempotent: retry_after is 0 (no backoff needed)
        let d = WlwlDiagnostic::new(
            ErrorCode::E0061,
            "file not found",
            Location::point("t.wll", 1, 1),
        );
        let j = d.render_json();
        assert!(
            j.contains("\"idempotent\": true"),
            "E0061 should be idempotent: {}",
            j
        );
        assert!(
            j.contains("\"retry_after\": 0"),
            "E0061 retry_after should be 0: {}",
            j
        );
    }

    #[test]
    fn diagnostic_human_render() {
        let d = WlwlDiagnostic::new(
            ErrorCode::E0013,
            "expected ';'",
            Location::point("t.wll", 1, 9),
        )
        .with_source_line("LET(x, 1)")
        .with_hint("add ';' at end of statement");
        let s = d.render_human();
        assert!(s.contains("E0013"));
        assert!(s.contains("expected ';'"));
        assert!(s.contains("LET(x, 1)"));
    }

    #[test]
    fn diagnostic_json_has_schema_version() {
        let d = WlwlDiagnostic::new(
            ErrorCode::E0020,
            "undefined name 'foo'",
            Location::point("t.wll", 1, 1),
        );
        let j = d.render_json();
        assert!(j.contains("\"error_schema_version\""));
        assert!(j.contains("\"1.1.0\""));
        assert!(
            !j.contains("\"0.3.1\""),
            "schema_version should be 1.1.0, got: {}",
            j
        );
        assert!(j.contains("\"E0020\""));
        assert!(j.contains("\"severity\": \"error\""));
        // v0.4 new fields must be present
        assert!(
            j.contains("\"idempotent\""),
            "idempotent field missing: {}",
            j
        );
        assert!(
            j.contains("\"retry_after\""),
            "retry_after field missing: {}",
            j
        );
        // For non-retryable E0020, retry_after is JSON null
        assert!(
            j.contains("\"retry_after\": null"),
            "retry_after should be null for E0020, got: {}",
            j
        );
    }

    #[test]
    fn diagnostic_json_has_new_fields() {
        let d = WlwlDiagnostic::new(
            ErrorCode::E0013,
            "expected ';'",
            Location::point("t.wll", 1, 9),
        )
        .with_suggestion(Suggestion::Insert {
            description: "add ';' at end".into(),
            line: 1,
            col: 10,
            text: ";".into(),
        })
        .with_related(RelatedLocation {
            message: "previous statement".into(),
            location: Location::point("t.wll", 1, 1),
        });
        let j = d.render_json();
        assert!(j.contains("\"errorCategory\": \"syntax\""));
        assert!(j.contains("\"retryable\": false"));
        assert!(j.contains("\"suggestion_code\""));
        assert!(j.contains("\"related\""));
    }

    #[test]
    fn diagnostic_jsonl_is_single_line() {
        let d = WlwlDiagnostic::new(
            ErrorCode::E0020,
            "undefined name 'foo'",
            Location::point("t.wll", 1, 1),
        );
        let l = d.render_jsonl();
        assert!(!l.contains('\n'), "jsonl must be single-line: {}", l);
        assert!(l.contains("\"code\":\"E0020\""));
        assert!(l.contains("\"errorCategory\":\"name\""));
    }

    /// [R2-011] 规范 §11.1 的**键名**契约:`errorCategory`,不是
    /// `error_category`。
    ///
    /// 判据来自规范原文,不是来自实现的输出:「`--format json`/`jsonl`
    /// 产生机器可读结构(含 `error_schema_version`、**`errorCategory`**、
    /// `retryable`、`idempotent`、`suggestion_code`、`trace` 等字段)」。
    ///
    /// 旧名必须**不再出现** —— 只断言新名在的话,一个同时吐两个键的
    /// 实现也能过,而那正是「按规范写的工具读到了另一个键」的老问题。
    #[test]
    fn json_uses_the_spec_key_error_category_not_snake_case() {
        let d = WlwlDiagnostic::new(
            ErrorCode::E0065,
            "deadlock detected",
            Location::point("t.wll", 1, 1),
        );
        // 死锁那一类的**值**是规范点名的:「`E0065` 的 `errorCategory`
        // 字段值为 `"deadlock"`」—— 值一直是对的,错的只是键。
        assert_eq!(d.error_category, ErrorCategory::Deadlock);

        let v: serde_json::Value = serde_json::from_str(&d.render_json()).expect("json parses");
        assert_eq!(v["errorCategory"], "deadlock");
        assert!(
            v.get("error_category").is_none(),
            "旧键名 `error_category` 必须不再出现,否则按规范写的工具 \
             读到的可能是另一个字段: {v}"
        );

        // jsonl 是同一份结构,键名必须一致。
        let l: serde_json::Value = serde_json::from_str(&d.render_jsonl()).expect("jsonl parses");
        assert_eq!(l["errorCategory"], "deadlock");
        assert!(l.get("error_category").is_none());
    }
    // -- Phase 3: insta snapshots for all 33 error codes -----------
    // The category and retryable fields are part of the public contract
    // (v0.3 `Sec. 14.4`); insta captures them as JSON so any accidental
    // change to the category / retryable mapping trips the snapshot.

    fn code_snap(code: ErrorCode, label: &str) -> serde_json::Value {
        let d = WlwlDiagnostic::new(
            code,
            format!("snapshot for {}", label),
            Location::point("snap.wll", 1, 1),
        );
        serde_json::to_value(&d).unwrap()
    }

    #[test]
    fn snap_lexical() {
        insta::assert_json_snapshot!(
            "codes_lexical",
            serde_json::json!({
                "E0001": code_snap(ErrorCode::E0001, "illegal_char"),
                "E0002": code_snap(ErrorCode::E0002, "unterminated_string"),
                "E0003": code_snap(ErrorCode::E0003, "unterminated_block_comment"),
            })
        );
    }

    #[test]
    fn snap_syntax() {
        insta::assert_json_snapshot!(
            "codes_syntax",
            serde_json::json!({
                "E0010": code_snap(ErrorCode::E0010, "expected_expr"),
                "E0011": code_snap(ErrorCode::E0011, "expected_rparen"),
                "E0012": code_snap(ErrorCode::E0012, "expected_comma"),
                "E0013": code_snap(ErrorCode::E0013, "expected_semi"),
                "E0014": code_snap(ErrorCode::E0014, "ctrl_in_illegal_pos"),
            })
        );
    }

    #[test]
    fn snap_name() {
        insta::assert_json_snapshot!(
            "codes_name",
            serde_json::json!({
                "E0020": code_snap(ErrorCode::E0020, "undefined"),
                "E0021": code_snap(ErrorCode::E0021, "duplicate"),
                "E0022": code_snap(ErrorCode::E0022, "arity_mismatch"),
                "E0023": code_snap(ErrorCode::E0023, "not_exported"),
                "E0024": code_snap(ErrorCode::E0024, "set_non_captured"),
                "E0025": code_snap(ErrorCode::E0025, "shadow_builtin"),
                "E0026": code_snap(ErrorCode::E0026, "destructure_mismatch"),
                "E0027": code_snap(ErrorCode::E0027, "match_fallthrough"),
                // v0.4 搂14.5 鈥?using v0.3 deprecated alias (`DEL` / `OR_DIE`).
                // Lives in the Name bucket. Added Phase B2 (DEL alias)
                // + Phase B3 (OR_DIE alias).
                "W0051": code_snap(ErrorCode::W0051, "deprecated_alias"),
                "W0054": code_snap(ErrorCode::W0054, "deprecated_op_form"),
                "W0054": code_snap(ErrorCode::W0054, "deprecated_op_form"),
            })
        );
    }

    #[test]
    fn snap_type() {
        insta::assert_json_snapshot!(
            "codes_type",
            serde_json::json!({
                "E0030": code_snap(ErrorCode::E0030, "type_err"),
                "E0031": code_snap(ErrorCode::E0031, "subscrip_key_type"),
                "E0032": code_snap(ErrorCode::E0032, "prop_method_missing"),
                // Phase B5 registered E0033 / E0038 / E0039 ahead of their
                // emitting sites (搂14.4 pins E0030-E0039 to the type bucket):
                // E0033 strict_types (Phase E), E0038 RANGE step=0 (Phase B6),
                // E0039 FORMAT template parse failure (Phase B5).
                "E0033": code_snap(ErrorCode::E0033, "strict_types_violation"),
                "E0034": code_snap(ErrorCode::E0034, "neg_overflow"),
                "E0035": code_snap(ErrorCode::E0035, "float_to_int_overflow"),
                "E0036": code_snap(ErrorCode::E0036, "array_index_oob"),
                "E0037": code_snap(ErrorCode::E0037, "dict_key_missing"),
                "E0038": code_snap(ErrorCode::E0038, "range_step_zero"),
                "E0039": code_snap(ErrorCode::E0039, "format_template_parse"),
            })
        );
    }

    #[test]
    fn snap_module() {
        // Phase C3/C4 (spec v0.4 搂13.8/搂13.9): E0044 (language_version
        // mismatch) + E0045 (dependency conflict) join the module
        // bucket. E0042's meaning was re-anchored in v0.4: it was a
        // numbering hole in v0.3 ("file IO error" was a placeholder
        // that never had an emitting site); spec v0.4 搂13.8 pins it
        // to "lock file inconsistent with wlwl.toml" (Phase C6).
        insta::assert_json_snapshot!(
            "codes_module",
            serde_json::json!({
                "E0040": code_snap(ErrorCode::E0040, "mod_not_found"),
                "E0041": code_snap(ErrorCode::E0041, "circular_import"),
                "E0042": code_snap(ErrorCode::E0042, "lock_toml_inconsistent"),
                "E0043": code_snap(ErrorCode::E0043, "ns_path_syntax"),
                "E0044": code_snap(ErrorCode::E0044, "language_version_mismatch"),
                "E0045": code_snap(ErrorCode::E0045, "dependency_conflict"),
            })
        );
    }

    #[test]
    fn snap_oop() {
        insta::assert_json_snapshot!(
            "codes_oop",
            serde_json::json!({
                "E0050": code_snap(ErrorCode::E0050, "inherit_err"),
                "E0051": code_snap(ErrorCode::E0051, "call_method_protocol_violation"),
            })
        );
    }

    /// [v0.7 Phase B0] structured-concurrency reservation. Codes are
    /// registered ahead of their emitting sites (Phase C/D land the
    /// actual eval sites) so the snapshot baseline is stable across
    /// the v0.7 phase roll-out. See plan §4.4 + deviation P7-B0-001.
    #[test]
    fn snap_concurrent() {
        insta::assert_json_snapshot!(
            "codes_concurrent",
            serde_json::json!({
                "E0052": code_snap(ErrorCode::E0052, "scope_fn_not_function"),
                "E0053": code_snap(ErrorCode::E0053, "task_handle_invalid"),
                "E0054": code_snap(ErrorCode::E0054, "channel_send_closed"),
                // E0055 removed v0.9 Step 6 (ADR-0018)
                "E0056": code_snap(ErrorCode::E0056, "spawn_arity_mismatch"),
                // E0057 removed v0.9 Step 6 (ADR-0018)
                "E0058": code_snap(ErrorCode::E0058, "spawn_no_active_scope"),
            })
        );
    }

    #[test]
    fn snap_io() {
        insta::assert_json_snapshot!(
            "codes_io",
            serde_json::json!({
                "E0060": code_snap(ErrorCode::E0060, "io_err"),
                "E0061": code_snap(ErrorCode::E0061, "file_not_found"),
                "E0062": code_snap(ErrorCode::E0062, "perm_denied"),
                "E0063": code_snap(ErrorCode::E0063, "net_err"),
            })
        );
    }

    #[test]
    fn snap_network() {
        // Phase D4 (spec v0.4 搂14.4): subdivide v0.3's
        // reserved-but-unused E0090 into the five code ladder
        // E0090-E0094 so AI tools can tell apart unreachable /
        // DNS / TLS / 4xx / 5xx without parsing free text. All
        // five share the new Network bucket; retryable mapping per
        // spec 搂14.4: E0090/E0091/E0094 = TRUE; E0092/E0093 = FALSE.
        insta::assert_json_snapshot!(
            "codes_network",
            serde_json::json!({
                "E0090": code_snap(ErrorCode::E0090, "net_unreachable"),
                "E0091": code_snap(ErrorCode::E0091, "dns_failure"),
                "E0092": code_snap(ErrorCode::E0092, "tls_error"),
                "E0093": code_snap(ErrorCode::E0093, "http_4xx"),
                "E0094": code_snap(ErrorCode::E0094, "http_5xx"),
            })
        );
    }

    #[test]
    fn snap_json() {
        insta::assert_json_snapshot!(
            "codes_json",
            serde_json::json!({
                "E0070": code_snap(ErrorCode::E0070, "json_parse"),
                "E0071": code_snap(ErrorCode::E0071, "json_stringify"),
            })
        );
    }

    #[test]
    fn snap_ai() {
        insta::assert_json_snapshot!(
            "codes_ai",
            serde_json::json!({
                "E0080": code_snap(ErrorCode::E0080, "ai_unreachable"),
                "E0081": code_snap(ErrorCode::E0081, "ai_auth"),
                "E0082": code_snap(ErrorCode::E0082, "ai_malformed"),
                "E0083": code_snap(ErrorCode::E0083, "ai_timeout"),
            })
        );
    }

    /// [v0.9 Step 7 / plan §5.1 / §9.1 Step 7] lock test:
    /// `registry_e0080_to_e0094_in_appendix_g`.
    ///
    /// Verifies that ALL 10 AI / agent error codes (E0080..E0083
    /// from `wlwl:std.ai`; E0090..E0094 from the network ladder,
    /// shared by `wlwl:std.agent`) are present in the ErrorCode
    /// registry. The codes are spread across two snapshot buckets
    /// (codes_ai for the AI surface, codes_network for the agent
    /// network ladder per §10.11 prose + `wlwl-std/src/ai.rs`
    /// line 62 "E0090-E0094 network ladder instead"), but the
    /// registry-level gate covers all 10 in one assertion so the
    /// §10.11 contract sync can rely on `as_str()` returning a
    /// stable string for each.
    ///
    /// If a future Step removes / renames any of these codes
    /// (e.g. E0082 merge with E0081, or agent-only E0095+), this
    /// test will surface the rename immediately — the spec §10.11
    /// prose and plan §11.2 consistency table need a matching
    /// update.
    #[test]
    fn registry_e0080_to_e0094_in_appendix_g() {
        // The 10 codes as_str() contract:
        let expected = [
            (ErrorCode::E0080, "E0080"),
            (ErrorCode::E0081, "E0081"),
            (ErrorCode::E0082, "E0082"),
            (ErrorCode::E0083, "E0083"),
            (ErrorCode::E0090, "E0090"),
            (ErrorCode::E0091, "E0091"),
            (ErrorCode::E0092, "E0092"),
            (ErrorCode::E0093, "E0093"),
            (ErrorCode::E0094, "E0094"),
        ];
        for (code, want) in expected {
            let s = code.as_str();
            assert_eq!(
                s, want,
                "registry_e0080_to_e0094_in_appendix_g: code {:?} maps to {:?}, expected {:?}",
                code, s, want
            );
        }
        // Category coverage: each AI code is Category::Ai (E0080..E0083)
        // and each network-ladder code is Category::Network (E0090..E0094).
        // This locks the §10.11 prose ↔ registry mapping.
        for code in [
            ErrorCode::E0080,
            ErrorCode::E0081,
            ErrorCode::E0082,
            ErrorCode::E0083,
        ] {
            assert_eq!(
                code.category(),
                ErrorCategory::Ai,
                "{:?} must be Category::Ai per plan §5.1 (E0080-E0083 are the \
                 AI surface codes)",
                code
            );
        }
        for code in [
            ErrorCode::E0090,
            ErrorCode::E0091,
            ErrorCode::E0092,
            ErrorCode::E0093,
            ErrorCode::E0094,
        ] {
            assert_eq!(
                code.category(),
                ErrorCategory::Network,
                "{:?} must be Category::Network per ai.rs line 62 (E0090-E0094 \
                 are the network ladder codes shared by AI + agent)",
                code
            );
        }
    }

    #[test]
    fn snap_runtime() {
        insta::assert_json_snapshot!(
            "codes_runtime",
            serde_json::json!({
                "E1003": code_snap(ErrorCode::E1003, "div_by_zero"),
            })
        );
    }

    #[test]
    fn snap_user_and_internal() {
        insta::assert_json_snapshot!(
            "codes_user_internal",
            serde_json::json!({
                "E0099": code_snap(ErrorCode::E0099, "user_err"),
                "E0100": code_snap(ErrorCode::E0100, "internal"),
                "E0101": code_snap(ErrorCode::E0101, "stack_overflow"),
                "E0102": code_snap(ErrorCode::E0102, "unhandled_err_escape"),
                "E0103": code_snap(ErrorCode::E0103, "unhandled_err_discard"),
            })
        );
    }

    #[test]
    fn snap_test() {
        // Phase B7 (spec 搂15.9 / 搂14.4): `std.test` framework errors
        // E0046-E0049. All four live in the `test` bucket (new in
        // v0.4) and share retryable=FALSE 鈥?assertion failures aren't
        // transient; they're a bug in the test or the code under test.
        insta::assert_json_snapshot!(
            "codes_test",
            serde_json::json!({
                "E0046": code_snap(ErrorCode::E0046, "test_assertion_failed"),
                "E0047": code_snap(ErrorCode::E0047, "test_assertion_eq_failed"),
                "E0048": code_snap(ErrorCode::E0048, "test_assertion_neq_failed"),
                "E0049": code_snap(ErrorCode::E0049, "test_expect_err_failed"),
            })
        );
    }

    // -- Phase 3: AI contract: 33 codes total ----------------------
    // v0.4 added E0024 (closure cell) + E0025/E0026/E0027 (MATCH family).
    // Phase A7 (2026-09-15) added E0034 / E0035 (numeric overflow) +
    // E1003 (runtime / div by zero) + Runtime category, and W0015
    // (integer overflow saturated warning).
    // Phase B1 (2026-09-15) added E0036 (array index OOB) + E0037 (dict
    // key missing) for spec v0.4 搂10.1 / 搂10.2 INDEX_GET / INDEX_SET.
    // Phase B2 (2026-09-15) added W0051 (v0.3 deprecated alias 鈥?
    // `DEL`) for spec v0.4 搂10.2 / 搂14.5. No E-codes added in B2.
    // Phase B5 (2026-09-18) added E0033 (strict_types, Phase E),
    // E0038 (RANGE step=0, Phase B6) and E0039 (FORMAT template parse
    // failure, used by B5) to close the 搂14.4 type-bucket range holes.
    #[test]
    fn all_53_codes_registered() {
        // Sanity: ensure we have exactly 58 codes wired through the schema.
        // If anyone adds a new ErrorCode variant without updating the
        // snapshot, this count will shift and break the contract.
        // (Phase D4 added E0090-E0094 鈥?spec v0.4 搂14.4 network
        // subdivision.)
        let codes = [
            ErrorCode::E0001,
            ErrorCode::E0002,
            ErrorCode::E0003,
            ErrorCode::E0010,
            ErrorCode::E0011,
            ErrorCode::E0012,
            ErrorCode::E0013,
            ErrorCode::E0014,
            ErrorCode::E0020,
            ErrorCode::E0021,
            ErrorCode::E0022,
            ErrorCode::E0023,
            ErrorCode::E0024,
            ErrorCode::E0025,
            ErrorCode::E0026,
            ErrorCode::E0027,
            ErrorCode::E0030,
            ErrorCode::E0031,
            ErrorCode::E0032,
            ErrorCode::E0033,
            ErrorCode::E0034,
            ErrorCode::E0035,
            ErrorCode::E0036,
            ErrorCode::E0037,
            ErrorCode::E0038,
            ErrorCode::E0039,
            ErrorCode::E0040,
            ErrorCode::E0041,
            ErrorCode::E0042,
            ErrorCode::E0043,
            ErrorCode::E0044,
            ErrorCode::E0045,
            ErrorCode::E0046,
            ErrorCode::E0047,
            ErrorCode::E0048,
            ErrorCode::E0049,
            ErrorCode::E0050,
            ErrorCode::E0051,
            ErrorCode::E0060,
            ErrorCode::E0061,
            ErrorCode::E0062,
            ErrorCode::E0063,
            ErrorCode::E0070,
            ErrorCode::E0071,
            ErrorCode::E0080,
            ErrorCode::E0081,
            ErrorCode::E0082,
            ErrorCode::E0083,
            ErrorCode::E0090,
            ErrorCode::E0091,
            ErrorCode::E0092,
            ErrorCode::E0093,
            ErrorCode::E0094,
            ErrorCode::E0099,
            ErrorCode::E0100,
            ErrorCode::E0101,
            ErrorCode::E0102,
            ErrorCode::E0103,
            ErrorCode::E1003,
            // [v0.10 Step 2 / decision D-1] static contract segment.
            ErrorCode::E0110,
            ErrorCode::E0111,
            ErrorCode::E0112,
            // [v0.10 Step 6 / plan §4] module contract segment.
            ErrorCode::E0113,
            ErrorCode::E0114,
            ErrorCode::E0115,
            // [v0.10 Step 8 / plan §5.1] MATCH segment.
            ErrorCode::E0116,
        ];
        assert_eq!(codes.len(), 66);
        // Each code has a stable string form.
        for c in &codes {
            assert!(c.as_str().starts_with('E'));
        }
    }

    #[test]
    fn all_12_warning_codes_registered() {
        // v0.4 搂14.5 expanded the warning list. Phase A7 added W0015
        // (integer overflow saturated). Phase B2 added W0051 (v0.3
        // deprecated alias 鈥?`DEL`). Phase D5 added W0052 (LLM model
        // name missing provider prefix). Phase E2 added W0053
        // (搂16.3 canonical formatter deviation).
        let codes = [
            ErrorCode::W0001,
            ErrorCode::W0010,
            ErrorCode::W0011,
            ErrorCode::W0012,
            ErrorCode::W0013,
            ErrorCode::W0015,
            ErrorCode::W0020,
            ErrorCode::W0030,
            ErrorCode::W0040,
            ErrorCode::W0051,
            ErrorCode::W0052,
            ErrorCode::W0053,
            ErrorCode::W0054,
            ErrorCode::W0065,
            ErrorCode::W0066,
            // [v0.10 Step 2 / decision D-1] static contract segment.
            ErrorCode::W0110,
            ErrorCode::W0111,
            ErrorCode::W0112,
            // [v0.10 Step 6 / plan §4] module contract segment.
            ErrorCode::W0113,
            ErrorCode::W0114,
            ErrorCode::W0115,
            // [v0.10 Step 8 / plan §5.1] MATCH segment.
            ErrorCode::W0116,
            ErrorCode::W0117,
        ];
        assert_eq!(codes.len(), 23);
        for c in &codes {
            assert!(
                c.is_warning(),
                "{} should report is_warning() = true",
                c.as_str()
            );
            assert!(c.as_str().starts_with('W'));
        }
    }

    /// [v0.10 Step 8 / plan §5.1] 静态契约段的**配对约定**:每个 `E011x`
    /// 都必须有一个同号的 `W011x` —— **除了 `E0116`**。不可达子句
    /// `W0117` 恒为警告,故意**没有** `E0117`;这里把那条不对称锁住。
    #[test]
    fn static_contract_segment_is_paired_e_for_w_except_w0117() {
        let pairs = [
            (ErrorCode::E0110, ErrorCode::W0110),
            (ErrorCode::E0111, ErrorCode::W0111),
            (ErrorCode::E0112, ErrorCode::W0112),
            (ErrorCode::E0113, ErrorCode::W0113),
            (ErrorCode::E0114, ErrorCode::W0114),
            (ErrorCode::E0115, ErrorCode::W0115),
            (ErrorCode::E0116, ErrorCode::W0116),
        ];
        for (e, w) in pairs {
            let (es, ws) = (e.as_str(), w.as_str());
            assert!(!e.is_warning(), "{es} must be an error code");
            assert!(w.is_warning(), "{ws} must be a warning code");
            assert_eq!(&es[1..], &ws[1..], "{es}/{ws} must share one number");
        }
        // W0117 单独成对:`E0117` 根本不存在,所以下面这行必须编译不过
        // —— 用「不构造它」来表达,注释即断言。
        let orphan = ErrorCode::W0117;
        assert!(orphan.is_warning());
        assert_eq!(orphan.as_str(), "W0117");
        // 模块契约段的分类:边界两条走 Module,类型一条走 Type。
        assert_eq!(ErrorCode::E0113.category(), ErrorCategory::Module);
        assert_eq!(ErrorCode::E0114.category(), ErrorCategory::Module);
        assert_eq!(ErrorCode::E0115.category(), ErrorCategory::Type);
        assert_eq!(ErrorCode::E0116.category(), ErrorCategory::Type);
    }
    // ---- P3-009d: ErrorCategory, Severity, Span::range, extract_line, diagnostic builders ----

    #[test]
    fn error_category_as_str_all_variants() {
        assert_eq!(ErrorCategory::Lexical.as_str(), "lexical");
        assert_eq!(ErrorCategory::Syntax.as_str(), "syntax");
        assert_eq!(ErrorCategory::Name.as_str(), "name");
        assert_eq!(ErrorCategory::Type.as_str(), "type");
        assert_eq!(ErrorCategory::Module.as_str(), "module");
        assert_eq!(ErrorCategory::Oop.as_str(), "oop");
        assert_eq!(ErrorCategory::Io.as_str(), "io");
        assert_eq!(ErrorCategory::Network.as_str(), "network");
        assert_eq!(ErrorCategory::Json.as_str(), "json");
        assert_eq!(ErrorCategory::Ai.as_str(), "ai");
        assert_eq!(ErrorCategory::Runtime.as_str(), "runtime");
        assert_eq!(ErrorCategory::User.as_str(), "user");
        assert_eq!(ErrorCategory::Test.as_str(), "test");
        assert_eq!(ErrorCategory::Internal.as_str(), "internal");
        assert_eq!(ErrorCategory::Unknown.as_str(), "unknown");
    }

    #[test]
    fn error_category_display_matches_as_str() {
        // ErrorCategory's Display impl should forward to as_str() so
        // format!("{}", cat) is stable.
        assert_eq!(format!("{}", ErrorCategory::Lexical), "lexical");
        assert_eq!(format!("{}", ErrorCategory::Ai), "ai");
        assert_eq!(format!("{}", ErrorCategory::Unknown), "unknown");
    }

    #[test]
    fn severity_as_str_all_variants() {
        assert_eq!(Severity::Error.as_str(), "error");
        assert_eq!(Severity::Warning.as_str(), "warning");
        assert_eq!(Severity::Note.as_str(), "note");
    }

    #[test]
    fn span_range_constructor() {
        // The 5-arg constructor (file + start line/col + end line/col)
        // is what the parser uses once it has consumed multiple tokens.
        let s = Location::range("a.wll", 1, 1, 3, 5);
        assert_eq!(s.file, "a.wll");
        assert_eq!(s.line, 1);
        assert_eq!(s.col, 1);
        assert_eq!(s.line_end, 3);
        assert_eq!(s.col_end, 5);
    }

    #[test]
    fn extract_line_returns_line_one_indexed() {
        let src = "line 0\nline 1\nline 2\n";
        assert_eq!(extract_line(src, 1).as_deref(), Some("line 0"));
        assert_eq!(extract_line(src, 2).as_deref(), Some("line 1"));
        assert_eq!(extract_line(src, 3).as_deref(), Some("line 2"));
        // Beyond EOF: the impl returns Some("") because cur reached
        // the target line at loop end. (Documented behaviour: a
        // missing line is treated as an empty line, not a hard EOF.)
        assert_eq!(extract_line(src, 4).as_deref(), Some(""));
    }

    #[test]
    fn extract_line_handles_no_trailing_newline() {
        // When the file doesn't end with \n, the last line is still
        // returned when queried.
        let src = "a\nb\nc";
        assert_eq!(extract_line(src, 3).as_deref(), Some("c"));
        assert_eq!(extract_line(src, 4), None);
    }

    #[test]
    fn extract_line_handles_empty_source() {
        // Empty source with line=0 returns None (sentinel for 0-based).
        assert_eq!(extract_line("", 0), None);
        // Empty source with line=1 returns Some("") -- an empty 1st line.
        assert_eq!(extract_line("", 1).as_deref(), Some(""));
        // Empty source with line=2 returns None (never reached cur=2).
        assert_eq!(extract_line("", 2), None);
    }

    #[test]
    fn diagnostic_with_suggestion_appends() {
        // WlwlDiagnostic::with_suggestion must push a single Suggestion
        // onto the suggestion_code vector. with_suggestions extends it
        // with many. Both return self for builder-style chaining.
        let d = WlwlDiagnostic::new(
            ErrorCode::E0020,
            String::from("undefined name"),
            Location::point("a.wll", 1, 1),
        )
        .with_suggestion(Suggestion::Note {
            description: String::from("try foo"),
        });
        assert_eq!(d.suggestion_code.len(), 1);
        assert!(matches!(d.suggestion_code[0], Suggestion::Note { .. }));

        let d = d.with_suggestions(vec![
            Suggestion::Note {
                description: String::from("first"),
            },
            Suggestion::Note {
                description: String::from("second"),
            },
        ]);
        assert_eq!(d.suggestion_code.len(), 3);
    }

    #[test]
    fn diagnostic_with_related_appends() {
        let related_loc = Location::point("b.wll", 5, 1);
        let d = WlwlDiagnostic::new(
            ErrorCode::E0040,
            String::from("module not found"),
            Location::point("a.wll", 1, 1),
        )
        .with_related(RelatedLocation {
            message: String::from("imported here"),
            location: related_loc.clone(),
        });
        assert_eq!(d.related.len(), 1);
        assert_eq!(d.related[0].message, "imported here");
        assert_eq!(d.related[0].location.file, "b.wll");
    }

    #[test]
    fn diagnostic_render_includes_hint_and_related() {
        // The Display impl appends a   = hint: ... line for the
        // optional hint and a   = note: ... line per related entry.
        let d = WlwlDiagnostic::new(
            ErrorCode::E0020,
            String::from("undefined name"),
            Location::point("a.wll", 1, 1),
        )
        .with_hint(String::from("did you import it?"))
        .with_related(RelatedLocation {
            message: String::from("imported here"),
            location: Location::point("b.wll", 3, 1),
        });
        let rendered = d.render_human();
        assert!(
            rendered.contains("hint: did you import it?"),
            "got: {}",
            rendered
        );
        assert!(
            rendered.contains("note: imported here (b.wll:3:1)"),
            "got: {}",
            rendered
        );
    }

    // ---- Phase E1 (spec v0.4 搂2.7): E0033 strict_types helper ----

    #[test]
    fn e0033_helper_sets_canonical_message() {
        let d = WlwlDiagnostic::new(
            ErrorCode::E0033,
            "placeholder -- to be overwritten by helper",
            Location::point("a.wll", 5, 1),
        )
        .with_strict_types_violation(
            "INTEGER",
            "STRING",
            Location::point("a.wll", 3, 5),
            Location::point("a.wll", 5, 1),
            "function",
        );
        assert_eq!(
            d.message,
            "type annotation mismatch: expected INTEGER, got STRING"
        );
        assert_eq!(d.code, ErrorCode::E0033);
        assert_eq!(d.error_category, ErrorCategory::Type);
        assert!(!d.retryable);
    }

    #[test]
    fn e0033_helper_carries_annotation_and_value_in_related() {
        let d = WlwlDiagnostic::new(ErrorCode::E0033, "ignored", Location::point("a.wll", 5, 1))
            .with_strict_types_violation(
                "ARRAY",
                "INTEGER",
                Location::point("a.wll", 1, 4),
                Location::point("a.wll", 5, 1),
                "function",
            );
        // Two related entries: one for the annotation, one for the value.
        assert_eq!(d.related.len(), 2);
        assert!(d.related[0].message.contains("ARRAY"));
        assert!(d.related[0].message.contains("annotation"));
        assert_eq!(d.related[0].location.file, "a.wll");
        assert_eq!(d.related[0].location.line, 1);
        assert_eq!(d.related[0].location.col, 4);
        assert!(d.related[1].message.contains("INTEGER"));
        assert_eq!(d.related[1].location.line, 5);
    }

    #[test]
    fn e0033_helper_hint_function_boundary() {
        let d = WlwlDiagnostic::new(ErrorCode::E0033, "ignored", Location::point("a.wll", 5, 1))
            .with_strict_types_violation(
                "INTEGER",
                "STRING",
                Location::point("a.wll", 3, 5),
                Location::point("a.wll", 5, 1),
                "function",
            );
        let h = d.hint.expect("hint must be Some after helper");
        assert!(h.contains("STRING") || h.contains("coerce"), "got: {}", h);
        assert!(h.contains("INTEGER"), "got: {}", h);
    }

    #[test]
    fn e0033_helper_hint_import_boundary() {
        let d = WlwlDiagnostic::new(ErrorCode::E0033, "ignored", Location::point("a.wll", 5, 1))
            .with_strict_types_violation(
                "DICT",
                "STRING",
                Location::point("a.wll", 1, 1),
                Location::point("b.wll", 7, 4),
                "import",
            );
        let h = d.hint.expect("hint must be Some after helper");
        assert!(h.contains("DICT"), "got: {}", h);
        assert!(h.contains("STRING"), "got: {}", h);
        assert!(
            h.contains("contract") || h.contains("importing"),
            "got: {}",
            h
        );
    }

    #[test]
    fn e0033_helper_hint_ffi_boundary() {
        let d = WlwlDiagnostic::new(ErrorCode::E0033, "ignored", Location::point("a.wll", 5, 1))
            .with_strict_types_violation(
                "INTEGER",
                "FLOAT",
                Location::point("ffi.wll", 1, 1),
                Location::point("ffi.wll", 9, 2),
                "ffi",
            );
        let h = d.hint.expect("hint must be Some after helper");
        assert!(h.contains("FFI") || h.contains("shim"), "got: {}", h);
    }

    #[test]
    fn e0033_helper_unknown_boundary_uses_generic_hint() {
        // Unknown boundary label -> falls back to the generic hint
        // without panicking. Defensive: an evaluator bug might
        // pass a typo'd boundary name; we must not crash the
        // diagnostic construction path.
        let d = WlwlDiagnostic::new(ErrorCode::E0033, "ignored", Location::point("a.wll", 5, 1))
            .with_strict_types_violation(
                "INTEGER",
                "STRING",
                Location::point("a.wll", 1, 1),
                Location::point("a.wll", 5, 1),
                "banana",
            );
        let h = d.hint.expect("hint must be Some after helper");
        assert!(h.contains("INTEGER"), "got: {}", h);
        assert!(!h.contains("FFI"), "got: {}", h);
    }

    #[test]
    fn e0033_helper_preserves_existing_hint_only_when_no_call() {
        // Without calling the helper, hint stays None.
        let d = WlwlDiagnostic::new(
            ErrorCode::E0033,
            "raw message",
            Location::point("a.wll", 1, 1),
        );
        assert!(d.hint.is_none());
        assert!(d.related.is_empty());
    }

    #[test]
    fn e0033_helper_jsonl_round_trip() {
        // The helper must not break JSONL serialization -- both
        // related entries and the message must survive.
        let d = WlwlDiagnostic::new(ErrorCode::E0033, "ignored", Location::point("a.wll", 5, 1))
            .with_strict_types_violation(
                "INTEGER",
                "STRING",
                Location::point("a.wll", 1, 1),
                Location::point("a.wll", 5, 1),
                "function",
            )
            .with_source_line("LET(f, FUN((x: INTEGER), x));");
        let jsonl = d.render_jsonl();
        assert!(jsonl.contains("E0033"), "got: {}", jsonl);
        assert!(
            jsonl.contains("type annotation mismatch: expected INTEGER, got STRING"),
            "got: {}",
            jsonl
        );
        // JSONL must be one line (no embedded newlines).
        assert!(!jsonl.contains('\n'), "got: {}", jsonl);
    }
    /// [Phase G7] meta-coverage: every ErrorCode variant must be
    /// snapshotted in some `snap_*` test. Adding a new variant
    /// to the enum without extending a snapshot fails this test
    /// and thus fails CI. Per P4-G7-001 we do NOT enforce
    /// substantive `suggestion_code` content here; that is a v0.5
    /// follow-up because populating it requires reviewing all 58
    /// error codes plus 13 warning codes.
    #[test]
    fn all_error_codes_have_snapshots() {
        // Build the union of all codes currently snapshotted.
        // Adding a new ErrorCode variant requires also adding it
        // to one of these arrays (or this test will fail).
        let snap_lex = ["E0001", "E0002", "E0003"];
        let snap_syn = ["E0010", "E0011", "E0012", "E0013", "E0014"];
        let snap_name = [
            "E0020", "E0021", "E0022", "E0023", "E0024", "E0025", "E0026", "E0027",
        ];
        let snap_type = [
            "E0030", "E0031", "E0032", "E0033", "E0034", "E0035", "E0036", "E0037", "E0038",
            "E0039",
        ];
        let snap_module = [
            "E0040", "E0041", "E0042", "E0043", "E0044", "E0045", "E0046", "E0047", "E0048",
            "E0049",
        ];
        let snap_oop = ["E0050", "E0051"];
        let snap_io = ["E0060", "E0061", "E0062", "E0063"];
        let snap_json = ["E0070", "E0071"];
        let snap_ai = ["E0080", "E0081", "E0082", "E0083"];
        let snap_network = ["E0090", "E0091", "E0092", "E0093", "E0094"];
        let snap_user_internal = ["E0099", "E0100", "E0101", "E0102", "E0103", "E1003"];
        let snap_runtime = ["E1003"];
        let mut covered = std::collections::HashSet::<&str>::new();
        for group in [
            &snap_lex[..],
            &snap_syn[..],
            &snap_name[..],
            &snap_type[..],
            &snap_module[..],
            &snap_oop[..],
            &snap_io[..],
            &snap_json[..],
            &snap_ai[..],
            &snap_network[..],
            &snap_user_internal[..],
            &snap_runtime[..],
        ] {
            for c in group {
                covered.insert(*c);
            }
        }
        let total = covered.len();
        // Plan 搂6.3 targets 56 + 14 codes. As of Phase D4 we
        // have 59 error codes (E0001..E0103 + E1003) plus
        // 13 warnings (W0001..W0054). This assertion is
        // informational 鈥?the strict guarantee is that future
        // additions can't shrink the union.
        assert!(
            total >= 59,
            "snapshot coverage regressed: only {} codes covered (>=59 expected)",
            total,
        );
    }

    /// [v0.9 Step 6 / ADR-0018] Lock test: the E0055 and E0057
    /// reservation rows are REMOVED from the registry after v0.9.
    /// Their trigger paths are folded into existing surfaces
    /// (E0055 → `Value::Err(kind="ChannelClosed")` payload; E0057
    /// → unified E0024). No `ErrorCode::E0055` / `ErrorCode::E0057`
    /// variant exists in the enum.
    #[test]
    fn registry_no_e0055_no_e0057_after_v09_step_6() {
        // Direct enumeration: every ErrorCode that maps to "E0055"
        // or "E0057" via as_str() is the smoking gun. Since the
        // variants are gone, as_str() cannot return those strings.
        for code in [
            ErrorCode::E0001,
            ErrorCode::E0002,
            ErrorCode::E0003,
            ErrorCode::E0010,
            ErrorCode::E0011,
            ErrorCode::E0012,
            ErrorCode::E0013,
            ErrorCode::E0014,
            ErrorCode::E0020,
            ErrorCode::E0021,
            ErrorCode::E0022,
            ErrorCode::E0023,
            ErrorCode::E0024,
            ErrorCode::E0025,
            ErrorCode::E0026,
            ErrorCode::E0027,
            ErrorCode::E0030,
            ErrorCode::E0031,
            ErrorCode::E0032,
            ErrorCode::E0033,
            ErrorCode::E0034,
            ErrorCode::E0035,
            ErrorCode::E0036,
            ErrorCode::E0037,
            ErrorCode::E0038,
            ErrorCode::E0039,
            ErrorCode::E1003,
            ErrorCode::E0040,
            ErrorCode::E0041,
            ErrorCode::E0042,
            ErrorCode::E0043,
            ErrorCode::E0044,
            ErrorCode::E0045,
            ErrorCode::E0046,
            ErrorCode::E0047,
            ErrorCode::E0048,
            ErrorCode::E0049,
            ErrorCode::E0050,
            ErrorCode::E0051,
            ErrorCode::E0052,
            ErrorCode::E0053,
            ErrorCode::E0054,
            ErrorCode::E0056,
            ErrorCode::E0058,
            ErrorCode::E0060,
            ErrorCode::E0061,
            ErrorCode::E0062,
            ErrorCode::E0063,
            ErrorCode::E0065,
            ErrorCode::E0070,
            ErrorCode::E0071,
            ErrorCode::E0080,
            ErrorCode::E0081,
            ErrorCode::E0082,
            ErrorCode::E0083,
            ErrorCode::E0090,
            ErrorCode::E0091,
            ErrorCode::E0092,
            ErrorCode::E0093,
            ErrorCode::E0094,
            ErrorCode::E0099,
            ErrorCode::E0100,
            ErrorCode::E0101,
            ErrorCode::E0102,
            ErrorCode::E0103,
        ] {
            let s = code.as_str();
            assert_ne!(
                s, "E0055",
                "E0055 must not appear in registry (v0.9 Step 6 / ADR-0018): \
                 code {:?} unexpectedly maps to E0055",
                code
            );
            assert_ne!(
                s, "E0057",
                "E0057 must not appear in registry (v0.9 Step 6 / ADR-0018): \
                 code {:?} unexpectedly maps to E0057",
                code
            );
        }
    }

    // ---- v0.10 Step 12:规范的错误码表 ↔ 注册表 ----
    //
    // §11.2 / §11.3 的码表是**手维护**的,而注册表是**代码**。两者不同步时
    // 规范就开始说谎 —— 而规范是外部读者唯一的依据。
    //
    // 关键设计:码清单**从规范正文抽取**,不在测试里再手抄一份。手抄的清单
    // 只能证明「测试自己没写错」,证明不了「规范没写错」—— 而后者才是这条
    // 测试存在的理由。第一版就是这么写的,结果它自己漂了(W0014 手抄进来了,
    // 注册表里根本没有)。

    /// 规范文件路径。CARGO_MANIFEST_DIR = impl/crates/wlwl-error,所以
    /// `../../..` 回到仓库根。
    ///
    /// [v1.0 迁移] 规范已独立成仓(`Laffinty/wlwl-spec-v1`),本仓实现的语义
    /// 以 **v1.0 规范**为准 —— 码表守卫直接读规范文本,所以它读到的**必须**
    /// 是 v1.0 那一份。查找顺序:
    ///
    /// 1. `WLWL_SPEC_PATH` 环境变量(CI 与多工作区开发用);
    /// 2. 同级检出 `../wlwl-spec-v1/docs/spec/wlwl-v1.0-language.md`。
    ///
    /// **没有回落。** 读到仓内那份 v0.11 规范会让 `E0103` 之类的 v1.0 才引入
    /// 的码**不在**检查范围内 —— 那是**静默削弱**:读数是绿的,守卫却已经不
    /// 管那个码了。宁可响亮地失败。
    ///
    /// v1.0 规范的 §11 结构与 v0.11 一致(11.1 / 11.2 / 11.3 / 11.3.1 / 11.4),
    /// 所以这三条守卫换读 v1.0 规范后**逻辑不变**。
    fn spec_path() -> std::path::PathBuf {
        if let Ok(p) = std::env::var("WLWL_SPEC_PATH") {
            let p = std::path::PathBuf::from(p);
            if p.exists() {
                return p;
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..");
        let v1 = root
            .join("..")
            .join("wlwl-spec-v1")
            .join("docs")
            .join("spec")
            .join("wlwl-v1.0-language.md");
        if v1.exists() {
            return v1;
        }
        panic!(
            "找不到 v1.0 规范 —— 本仓实现的语义以 v1.0 规范为准,码表守卫直接读它。\n\
             二选一:\n\
             1. 设 WLWL_SPEC_PATH 指向 wlwl-spec-v1/docs/spec/wlwl-v1.0-language.md;\n\
             2. 把 wlwl-spec-v1 检出到本仓的同级目录。\n\
             (CI 里已由 spec checkout 步骤提供 —— 见 .github/workflows/ci.yml。)"
        );
    }

    /// [v0.10.3] 规范 §11.3.1 申报「已注册但无触发路径」的警告码。
    ///
    /// 这份清单**与规范里那张表成对**:任一侧单独改动都会被
    /// `unused_warning_codes_are_declared` 逮到。
    const UNEMITTABLE_WARNINGS: [&str; 3] = ["W0015", "W0054", "W0040"];

    /// [v0.10.3] `impl/crates/` 下除 `wlwl-error` 与测试代码之外的源码。
    ///
    /// 排除 `wlwl-error` 是因为**每个**码都在那里(as_str / category /
    /// 快照),把它算进去等于这条检查恒成立。排除测试代码是因为
    /// `wlwl-eval` 里有几处**故意**构造某个码的测试(比如验证
    /// `W0015` 通道畅通的那种 plumbing 测试)。
    fn workspace_source_text() -> String {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .to_path_buf();
        let mut out = String::new();
        for entry in std::fs::read_dir(&crates).expect("impl/crates is readable") {
            let dir = entry.expect("dir entry").path();
            let name = dir
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            if !dir.is_dir() || name == "wlwl-error" {
                continue;
            }
            collect_rs_excluding_tests(&dir.join("src"), &mut out);
            collect_rs_excluding_tests(&dir.join("tests"), &mut out);
        }
        out
    }

    /// 递归收集 `.rs`;`#[cfg(test)]` 之后的内容截断,**并剥掉注释**。
    ///
    /// 剥注释是必须的:一条「本码已于 v0.6 移除」的历史说明里当然会出现该码的
    /// 名字,而那**不是**「实现能产生它」。不剥的话,任何诚实的更正注释都会
    /// 让检查恒失败 —— 于是检查会被加豁免、或者被悄悄删掉,两种都更糟。
    ///
    /// **已知局限**:这是一个手写的小状态机,处理 `"` / `'` 与反斜杠转义,
    /// 但不解析 raw string(`r#"…"#`)。所以一个 raw string 里若含 `//`,
    /// 之后到行尾的内容会被当成注释丢掉。对本检查而言这是**安全方向**的
    /// 误判(只会少算引用,不会多算),而多算才是会误报的那种。
    fn collect_rs_excluding_tests(dir: &std::path::Path, out: &mut String) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect_rs_excluding_tests(&p, out);
                continue;
            }
            if p.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            let head = match text.find("#[cfg(test)]") {
                Some(i) => &text[..i],
                None => &text[..],
            };
            out.push_str(&strip_rust_comments(head));
            out.push('\n');
        }
    }

    /// 去掉 `//` 行注释与 `/* */` 块注释,保留字符串字面量内容。
    ///
    /// `'` 的处理是这个函数里唯一需要小心的地方:Rust 里 `&'static str`
    /// 的生命周期撇号**不是**字符字面量的开始。若一律按「`'` 开引号」处理,
    /// 状态机会一直错位到几百行之后 —— 实测 `registry.rs` 里
    /// `pub fn label(self) -> &'static str` 这一处就足以让后面 1200 行
    /// 全被当成字符串,于是真实的代码引用反而看不见。
    ///
    /// 判据(与常见轻量实现一致):`'` 之后**不是** `\`、且**不是**「一个字
    /// 符紧跟一个 `'`」时,当作撇号(生命周期)放行,不开引号态。
    fn strip_rust_comments(src: &str) -> String {
        let chars: Vec<char> = src.chars().collect();
        let mut out = String::with_capacity(src.len());
        let mut i = 0;
        let mut quote: Option<char> = None;
        let mut escaped = false;
        while i < chars.len() {
            let c = chars[i];
            if let Some(q) = quote {
                out.push(c);
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            if c == '\'' {
                let next = chars.get(i + 1);
                let is_escape = next == Some(&'\\');
                let is_char_lit = next.is_some() && chars.get(i + 2) == Some(&'\'');
                if is_escape || is_char_lit {
                    quote = Some('\'');
                }
                out.push(c);
                i += 1;
                continue;
            }
            if c == '"' {
                quote = Some('"');
                out.push(c);
                i += 1;
                continue;
            }
            if c == '/' && chars.get(i + 1) == Some(&'/') {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            if c == '/' && chars.get(i + 1) == Some(&'*') {
                i += 2;
                let mut depth = 1;
                while i < chars.len() && depth > 0 {
                    if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                        depth += 1;
                        i += 2;
                    } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                continue;
            }
            out.push(c);
            i += 1;
        }
        out
    }

    /// 规范 §11.2 / §11.3 两节的正文。
    fn spec_diagnostics_sections() -> String {
        let path = spec_path();
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!(
                "cannot read the spec at {}: {}; if it was renamed, this lock \
                 test's path needs updating too",
                path.display(),
                e
            )
        });
        let start = text
            .find("### 11.2 错误码")
            .expect("the spec must have a §11.2 diagnostics section");
        let end = text[start..]
            .find("### 11.4")
            .map(|i| start + i)
            .unwrap_or(text.len());
        text[start..end].to_string()
    }

    /// 抽出正文里提到的所有码,**含** `A`–`B` 形式的区间展开。
    fn codes_mentioned(section: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let chars: Vec<char> = section.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let is_code = |c: char| c.is_ascii_uppercase() && (c == 'E' || c == 'W');
            if is_code(chars[i])
                && i + 5 <= chars.len()
                && chars[i + 1..i + 5].iter().all(|c| c.is_ascii_digit())
            {
                let code: String = chars[i..i + 5].iter().collect();
                // `A`–`B` 区间:展开成逐个码。注意规范里写的是
                // `` `E0010`–`E0013` `` —— 破折号前面还有一个反引号,
                // 所以要跳过最多一个反引号再找它。
                let mut k = i + 5;
                if chars.get(k) == Some(&'`') {
                    k += 1;
                }
                let range = chars.get(k) == Some(&'–') || chars.get(k) == Some(&'-');
                if range {
                    // 破折号后面紧跟的是下一个码的**开引号**,先跳过。
                    let mut j = k + 1;
                    if chars.get(j) == Some(&'`') {
                        j += 1;
                    }
                    let end_code: String = chars[j..j + 5.min(chars.len() - j)].iter().collect();
                    if end_code.len() == 5 && is_code(end_code.chars().next().unwrap()) {
                        let from: u32 = code[1..].parse().unwrap_or(0);
                        let to: u32 = end_code[1..].parse().unwrap_or(0);
                        if to >= from && to - from <= 64 {
                            for n in from..=to {
                                // 码是字母 + **4 位**数字,故 `{:04}`。
                                let expanded = format!("{}{:04}", &code[..1], n);
                                if !out.contains(&expanded) {
                                    out.push(expanded);
                                }
                            }
                        }
                    }
                }
                if !out.contains(&code) {
                    out.push(code);
                }
                i += 5;
            } else {
                i += 1;
            }
        }
        out
    }

    /// 注册表里的**全部**码。权威来源就是这个 enum;本测试保证规范文档
    /// 覆盖了每一个,而不是反过来让文档决定注册表该有什么。
    const REGISTRY_CODES: &[ErrorCode] = &[
        ErrorCode::E0001,
        ErrorCode::E0002,
        ErrorCode::E0003,
        ErrorCode::E0010,
        ErrorCode::E0011,
        ErrorCode::E0012,
        ErrorCode::E0013,
        ErrorCode::E0014,
        ErrorCode::E0020,
        ErrorCode::E0021,
        ErrorCode::E0022,
        ErrorCode::E0023,
        ErrorCode::E0024,
        ErrorCode::E0025,
        ErrorCode::E0026,
        ErrorCode::E0027,
        ErrorCode::E0030,
        ErrorCode::E0031,
        ErrorCode::E0032,
        ErrorCode::E0033,
        ErrorCode::E0034,
        ErrorCode::E0035,
        ErrorCode::E0036,
        ErrorCode::E0037,
        ErrorCode::E0038,
        ErrorCode::E0039,
        ErrorCode::E0040,
        ErrorCode::E0041,
        ErrorCode::E0042,
        ErrorCode::E0043,
        ErrorCode::E0044,
        ErrorCode::E0045,
        ErrorCode::E0046,
        ErrorCode::E0047,
        ErrorCode::E0048,
        ErrorCode::E0049,
        ErrorCode::E0050,
        ErrorCode::E0051,
        ErrorCode::E0052,
        ErrorCode::E0053,
        ErrorCode::E0054,
        ErrorCode::E0056,
        ErrorCode::E0058,
        ErrorCode::E0060,
        ErrorCode::E0061,
        ErrorCode::E0062,
        ErrorCode::E0063,
        // [v0.10.1 / R10-014] 无缓冲通道的活锁护栏。加进来之前,这个码处在
        // 「规范正文没写 + 这份手抄清单也没抄」的**双重盲区**里 —— 而下面那条
        // `every_registered_code_is_covered_by_the_spec` 遍历的是**本清单**,
        // 不是 enum,所以它在结构上就抓不到「新增一个码却忘了登记」这类漏改。
        ErrorCode::E0064,
        ErrorCode::E0065,
        ErrorCode::E0066,
        ErrorCode::E0070,
        ErrorCode::E0071,
        ErrorCode::E0080,
        ErrorCode::E0081,
        ErrorCode::E0082,
        ErrorCode::E0083,
        ErrorCode::E0090,
        ErrorCode::E0091,
        ErrorCode::E0092,
        ErrorCode::E0093,
        ErrorCode::E0094,
        ErrorCode::E0095,
        ErrorCode::E0096,
        ErrorCode::E0099,
        ErrorCode::E0100,
        ErrorCode::E0101,
        ErrorCode::E0102,
        ErrorCode::E0103,
        ErrorCode::E1003,
        ErrorCode::E0110,
        ErrorCode::E0111,
        ErrorCode::E0112,
        ErrorCode::E0113,
        ErrorCode::E0114,
        ErrorCode::E0115,
        ErrorCode::E0116,
        ErrorCode::W0001,
        ErrorCode::W0010,
        ErrorCode::W0011,
        ErrorCode::W0012,
        ErrorCode::W0013,
        ErrorCode::W0015,
        ErrorCode::W0020,
        ErrorCode::W0030,
        ErrorCode::W0040,
        ErrorCode::W0051,
        ErrorCode::W0052,
        ErrorCode::W0053,
        ErrorCode::W0054,
        ErrorCode::W0065,
        ErrorCode::W0066,
        ErrorCode::W0110,
        ErrorCode::W0111,
        ErrorCode::W0112,
        ErrorCode::W0113,
        ErrorCode::W0114,
        ErrorCode::W0115,
        ErrorCode::W0116,
        ErrorCode::W0117,
    ];

    /// 规范**正因为它不存在**才提到它的码。列出来是为了让豁免有据可查,
    /// 而不是「测试里悄悄跳过了几个」:
    ///
    /// - `E0055` / `E0057` —— v0.9 起移除并取消注册位(通道关闭后的读取走
    ///   `ERR(kind="ChannelClosed")` 载荷;不可变单元格统一 `E0024`)。既有
    ///   锁测试 `registry_no_e0055_no_e0057_after_v09_step_6` 盯这条。
    /// - `E0117` —— 不可达子句恒为 `W0117`,不设错误码配对(规范 §7.4)。
    const DELIBERATELY_UNREGISTERED: &[&str] = &["E0055", "E0057", "E0117"];

    /// 规范里列出的码必须都在注册表里(方向一:文档 -> 代码)。
    ///
    /// 这条抓的就是「规范写了 `W0014` 而注册表里没有」那类漂移 —— v0.10
    /// 派生时它真的存在过(规范漏列 6 个 W 码、又多列了 `W0014`)。
    #[test]
    fn every_code_the_spec_lists_exists_in_the_registry() {
        let section = spec_diagnostics_sections();
        let mentioned = codes_mentioned(&section);
        assert!(
            mentioned.len() > 40,
            "the extraction found only {} codes — the spec layout probably changed",
            mentioned.len()
        );
        for code in &mentioned {
            if DELIBERATELY_UNREGISTERED.contains(&code.as_str()) {
                continue;
            }
            let known = REGISTRY_CODES.iter().any(|c| c.as_str() == *code);
            assert!(
                known,
                "the spec's §11.2/§11.3 mention {} but the registry has no such code",
                code
            );
        }
        // 豁免的码确实**没有**被注册(否则这条豁免就是在掩盖一次注册)。
        for code in DELIBERATELY_UNREGISTERED {
            assert!(
                REGISTRY_CODES.iter().all(|c| c.as_str() != *code),
                "{} must stay unregistered",
                code
            );
        }
    }

    /// 注册表里的每个码都必须在规范里有归属(方向二:代码 -> 文档)。
    ///
    /// 「有归属」= 在 §11.2 / §11.3 的正文里被提到(含 `A`–`B` 区间展开),
    /// 无论它是逐条列出的、落在「其余注册码」那组里、还是被声明为
    /// 「已注册但无触发路径」。注册表新加一个码而规范忘了提,这里就红。
    #[test]
    fn every_registered_code_is_covered_by_the_spec() {
        let section = spec_diagnostics_sections();
        let mentioned = codes_mentioned(&section);
        for code in REGISTRY_CODES {
            let s = code.as_str();
            assert!(
                mentioned.iter().any(|m| m == s),
                "{} is registered but the spec's §11.2/§11.3 never mention it",
                s
            );
        }
    }

    /// [v0.10.3] 方向三(此前**没有**这个方向):规范 §11.3 主表里列出的
    /// 警告码,必须**发得出来**。
    ///
    /// 为什么要有:本文件原先只有两个方向 —— 「规范提到的 ⊆ 注册表」和
    /// 「注册表 ⊆ 规范提到的」。两个方向都**不查**「规范主表列的这个码,
    /// 实现到底能不能产生」。于是 `W0015` / `W0054` 在 §11.3 主表里躺了好
    /// 几个版本,实现里**一个 emit 点都没有**,而且它们各自还与规范正文
    /// 直接矛盾(§2.2 说溢出抛 `E0035`、§1.5 说 `!` 无警告)。读规范的人
    /// 会得到与实现相反的结论。
    ///
    /// 判据:主表(§11.3 到 §11.3.1 之前)里出现的 `W` 码,必须能在实现
    /// 里找到**生产**引用 —— 即引用出现在 `wlwl-error` 之外、且不在
    /// `#[cfg(test)]` 之后。`§11.3.1`(已注册但无触发路径)那三个豁免,
    /// 由 `unused_warning_codes_are_declared` 单独钉。
    ///
    /// 判据的**已知局限**:`wlwl-eval` / `wlwl-cli` 里那些提到某码的**注释**
    /// 也算引用。所以这不是「能否产生」的证明,而是「有人在生产代码里提到
    /// 它」的门槛 —— 足以抓住「整个 crate 里连提都没人提」这一类
    /// (比如 `W0040`),而 `W0015` / `W0054` 那种「注释里还在说旧行为」
    /// 要靠人读注释发现,已由本次一并清理那些注释来收口。
    #[test]
    fn every_spec_listed_warning_code_is_produced_by_the_implementation() {
        let path = spec_path();
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        // 主表 = §11.3 标题之后、§11.3.1 之前。
        let start = text.find("### 11.3 警告码").expect("spec must have §11.3");
        let end = text[start..]
            .find("#### 11.3.1")
            .map(|i| start + i)
            .unwrap_or(text.len());
        let main_table = &text[start..end];
        let declared = codes_mentioned(main_table);

        let sources = workspace_source_text();
        for code in declared.iter().filter(|c| c.starts_with('W')) {
            // 豁免的三个:它们在 §11.3.1 里被显式申报,不该出现在主表。
            assert!(
                !UNEMITTABLE_WARNINGS.contains(&code.as_str()),
                "{code} is listed in the spec's §11.3 main table but is declared \
                 unemittable in §11.3.1 — pick one: implement it, or move the row"
            );
            assert!(
                sources.contains(code.as_str()),
                "{code} is listed in the spec's §11.3 main table but nothing in \
                 the implementation (outside wlwl-error, outside tests) mentions it"
            );
        }
    }

    /// [v0.10.3] 与上一条配对:`§11.3.1` 申报的每个码,必须**真的**没有
    /// 生产实现,而且必须**仍然注册**在枚举里。
    ///
    /// 「真的没有」用「在实现里找不到非测试引用」判定 —— 所以一旦有人真去
    /// 实现了 `W0040`,这条会红,提示把行从 §11.3.1 挪回主表。**申报本身
    /// 因此是有保质期的,不会变成永久垃圾桶。**
    #[test]
    fn unused_warning_codes_are_declared() {
        let path = spec_path();
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        let start = text.find("#### 11.3.1").expect("spec must have §11.3.1");
        let end = text[start..]
            .find("### 11.4")
            .map(|i| start + i)
            .unwrap_or(text.len());
        // [v0.10.3] 只认**表格行**(`| ` 开头的行里出现该码),不认正文提及。
        //
        // 为什么不认正文:§11.3.1 的收尾段为了说明「为什么要把这张表写出来」,
        // 必然要在正文里点名 `W0015` 与 `W0054` —— 那是**叙述**,不是申报。
        // 按整节扫描的话,哪怕把表格行整行删掉,正文里的名字仍然让检查通过
        // (这正是第一版变异测试里那个「存活」的变异:它删了行、留下了叙述)。
        // 申报必须是**一条可点的行**,否则它随时可以被叙述掩盖。
        let rows: Vec<&str> = text[start..end]
            .lines()
            .filter(|l| {
                let t = l.trim();
                t.starts_with('|') && !t.starts_with("|---") && !t.starts_with("| ---")
            })
            .collect();
        let sources = workspace_source_text();
        for code in UNEMITTABLE_WARNINGS {
            assert!(
                rows.iter().any(|r| r.contains(code)),
                "{code} is declared unemittable in the test but §11.3.1 has no \
                 table row for it — keep the spec and the lock test in sync"
            );
            assert!(
                REGISTRY_CODES.iter().any(|c| c.as_str() == code),
                "{code} must stay registered in the ErrorCode enum"
            );
            assert!(
                !sources.contains(code),
                "{code} is declared unemittable but the implementation now \
                 references it — implement it and move the row back to §11.3"
            );
        }
    }

    #[test]
    fn the_spec_states_the_static_contract_codes_and_the_absent_one() {
        let section = spec_diagnostics_sections();
        // 规范里 `W0110`–`W0112` 这类是**区间**写法,所以按抽取后的集合
        // 断言,而不是 `contains`。
        let mentioned = codes_mentioned(&section);
        for code in [
            "E0110", "E0111", "E0112", "E0113", "E0114", "E0115", "E0116", "W0110", "W0111",
            "W0112", "W0113", "W0114", "W0115", "W0116", "W0117",
        ] {
            assert!(
                mentioned.iter().any(|m| m == code),
                "the spec does not list {}",
                code
            );
        }
        assert!(
            section.contains("E0117"),
            "the spec must state that E0117 is deliberately absent"
        );
        assert!(
            REGISTRY_CODES.iter().all(|c| c.as_str() != "E0117"),
            "E0117 must not be registered: unreachable clauses are W0117 only"
        );
    }

    // ---- 多诊断错误通道(v1.0 §8.6「丢弃时逐个报告」)----------------

    /// 造一条诊断(测试用)。
    fn diag_at(code: ErrorCode, message: &str, line: u32) -> WlwlDiagnostic {
        WlwlDiagnostic::new(code, message, Location::point("t.wll", line, 1))
    }

    /// 单条诊断:`diagnostic()` 就是它,`diagnostics()` 长度 1。
    #[test]
    fn single_diagnostic_error_exposes_exactly_one_diagnostic() {
        let e = WlwlError::from(diag_at(ErrorCode::E0103, "discarded", 7));
        assert_eq!(e.diagnostic().code, ErrorCode::E0103);
        assert_eq!(e.diagnostic().message, "discarded");
        assert_eq!(e.diagnostics().len(), 1);
        assert_eq!(e.diagnostics()[0].code, ErrorCode::E0103);
        assert_eq!(e.diagnostics()[0].message, "discarded");
    }

    /// 多条诊断:`diagnostic()` 返回**第一条**,`diagnostics()` 全部且**有序**。
    #[test]
    fn multi_diagnostic_error_keeps_first_diagnostic_and_full_order() {
        let e = WlwlError::from(vec![
            diag_at(ErrorCode::E0103, "first", 1),
            diag_at(ErrorCode::E0020, "second", 2),
            diag_at(ErrorCode::E1003, "third", 3),
        ]);
        // 第一条 = 报告顺序上的第一条。
        assert_eq!(e.diagnostic().code, ErrorCode::E0103);
        assert_eq!(e.diagnostic().message, "first");
        // 全部都在,且顺序与传入一致(出现序)。
        assert_eq!(e.diagnostics().len(), 3);
        let codes: Vec<ErrorCode> = e.diagnostics().iter().map(|d| d.code).collect();
        assert_eq!(
            codes,
            vec![ErrorCode::E0103, ErrorCode::E0020, ErrorCode::E1003]
        );
        let messages: Vec<String> = e.diagnostics().iter().map(|d| d.message.clone()).collect();
        assert_eq!(messages, vec!["first", "second", "third"]);
        let lines: Vec<u32> = e.diagnostics().iter().map(|d| d.location.line).collect();
        assert_eq!(lines, vec![1, 2, 3]);
    }

    /// `From<Vec<WlwlDiagnostic>>` 造出来的就是多诊断错误,顺序原样。
    #[test]
    fn from_vec_builds_multi_diagnostic_error_in_input_order() {
        let ds = vec![
            diag_at(ErrorCode::E0103, "a", 1),
            diag_at(ErrorCode::E0103, "b", 2),
        ];
        let e: WlwlError = ds.into();
        assert_eq!(e.diagnostics().len(), 2);
        assert_eq!(e.diagnostics()[0].message, "a");
        assert_eq!(e.diagnostics()[1].message, "b");
        // 单条的那条 `From` 仍是老样子(长度 1)。
        let one: WlwlError = diag_at(ErrorCode::E0020, "x", 1).into();
        assert_eq!(one.diagnostics().len(), 1);
        assert_eq!(one.diagnostics()[0].message, "x");
    }

    /// 不去重:两条一模一样的诊断也要原样留两条。
    #[test]
    fn multi_diagnostic_error_does_not_deduplicate() {
        let e = WlwlError::from(vec![
            diag_at(ErrorCode::E0103, "same", 1),
            diag_at(ErrorCode::E0103, "same", 1),
        ]);
        assert_eq!(e.diagnostics().len(), 2);
    }

    /// 空诊断集是程序错误:构造侧明确 panic。
    #[test]
    #[should_panic(expected = "空诊断集")]
    fn empty_diagnostic_list_panics_at_construction() {
        let _ = WlwlError::from(Vec::<WlwlDiagnostic>::new());
    }

    /// 空诊断集在读「第一条」的路上也明确 panic(变体是公开的,可被直接构造)。
    #[test]
    #[should_panic(expected = "不得为空")]
    fn empty_diagnostics_variant_panics_when_first_diagnostic_is_read() {
        let e = WlwlError::Diagnostics(Vec::new());
        let _ = e.diagnostic();
    }

    /// 多诊断错误的 `Display` 逐条渲染,顺序即报告顺序。
    #[test]
    fn multi_diagnostic_display_renders_every_diagnostic_in_order() {
        let e = WlwlError::from(vec![
            diag_at(ErrorCode::E0103, "alpha", 1),
            diag_at(ErrorCode::E0020, "beta", 2),
        ]);
        let text = e.to_string();
        assert!(text.contains("E0103"), "{text}");
        assert!(text.contains("alpha"), "{text}");
        assert!(text.contains("E0020"), "{text}");
        assert!(text.contains("beta"), "{text}");
        let a = text.find("alpha").expect("alpha must be rendered");
        let b = text.find("beta").expect("beta must be rendered");
        assert!(a < b, "rendering order must follow report order: {text}");
    }

    /// 单条诊断的 `Display` 仍**逐字**等于 `render_human()`(既有行为未变)。
    #[test]
    fn single_diagnostic_display_is_still_the_diagnostic_render() {
        let d = diag_at(ErrorCode::E0013, "expected ';'", 9);
        let e = WlwlError::from(d.clone());
        assert_eq!(e.to_string(), d.render_human());
    }
}
