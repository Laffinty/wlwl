//! [v0.7 Phase B1] cooperative coroutine runtime skeleton.
//!
//! **Types only at this stage** -- no scheduler behaviour, no
//! state-machine conversion of `eval_expr`. The shape is fixed in
//! B1 so B4 (Task / Scope data) and B5 (Scheduler loop + CPS eval
//! conversion) can build on it without forward-declaration gymnastics.
//!
//! See plan §5.1, §5.1.1, §5.2, ADR-0014, ADR-0016 for the full design.
use std::collections::VecDeque;
use std::rc::Rc;
pub use wlwl_value::{RcHandle, Tag, TaskHandle, TaskId, YieldReason, RESUME_NON_SOCKET};

use wlwl_error::WlwlError;
use wlwl_value::{Outcome, Signal};

use crate::{Expr, Value};

/// Identifies a task slot within a single [`Scheduler`].
///
/// Cheap to copy; not a handle (see [`TaskHandle`] for what `SPAWN`
/// returns to user code).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScopeId(pub usize);

/// Identifies a channel slot within a single [`Scheduler`].
///
/// Re-exported alias to the full [`crate::channel::ChannelId`] type;
/// Task lifecycle state (plan §5.1.1).
///
/// Transitions:
/// - `Pending`    -- on `Scheduler::resume(task_id)` --&gt; `Running`
/// - `Running`    -- yields via [`YieldReason`] --&gt; `Suspended { tag, reason }`
/// - `Running`    -- body returns `Ok(v)` or `Err(e)` --&gt; `Done(...)`
/// - `Running`    -- parent scope cancelled --&gt; `Cancelled`
/// - `Suspended`  -- waiting event ready --&gt; `Running`
/// - `Suspended`  -- parent scope cancelled --&gt; `Cancelled`
/// - `Done` / `Cancelled` are terminal.
///
/// v0.9 Step 10 (plan §9.1): `Suspended` uses WasmFX-style
/// `Suspended { tag, payload }` field naming (ADR-0019 §4.4.4,
/// §4.4.1). `tag` mirrors [`YieldReason::tag`] and is the
/// algebraic-effect dispatch key; `reason` is the internal
/// scheduler bookkeeping carried over from v0.8. Construct via
/// [`TaskState::suspended`] so the two fields cannot drift apart.
#[derive(Debug, Clone)]
pub enum TaskState {
    Pending,
    Running,
    Suspended {
        /// WasmFX-style dispatch tag. Derived from `reason` via
        /// [`YieldReason::tag`]; callers must use
        /// [`TaskState::suspended`] to keep the pair consistent.
        tag: Tag,
        /// Internal scheduler wait condition.
        reason: YieldReason,
    },
    Done(Box<TaskResult>),
    Cancelled,
}

/// [X-02b / S1] 取消请求是否**豁免**于 `SHIELD` 的推迟。
///
/// 规范并发册 §17.3:「`SHIELD(fn)`: 调用 `fn` 并**屏蔽屏蔽块内收到的取消
/// 请求**」⇒ 默认(`Deferrable`)**按目标的状态**判定:目标当前在 `SHIELD`
/// 块内 ⇒ 推迟到它退出自己的屏蔽块。
///
/// 只有**作用域退出**这种**生命周期边界**才豁免(`Bypass`)—— 否则被屏蔽
/// 的子任务会活过 `SCOPE`,违反「子任务寿命不超过词法 `SCOPE`」那条结构化
/// 并发不变量(§6.7 的 S4)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShieldPolicy {
    /// 受屏蔽保护(默认):目标在 `SHIELD` 块内 ⇒ 推迟。
    Deferrable,
    /// 豁免(硬清理):无视目标的屏蔽状态,立即生效。
    Bypass,
}

impl TaskState {
    /// Build a `Suspended { tag, reason }` from a [`YieldReason`],
    /// deriving the WasmFX-style [`Tag`] in one place. Use this in
    /// every park path so the fields cannot diverge.
    pub fn suspended(reason: YieldReason) -> Self {
        TaskState::Suspended {
            tag: reason.tag(),
            reason,
        }
    }
}

/// Terminal value of a task body (plan §5.1.1 row "fn 返回").
#[derive(Debug, Clone)]
pub enum TaskResult {
    Ok(Value),
    /// User-level `ERR(...)` returned by the task body (plan §5.1.1
    /// "fn 返回 ERR(e) → Done(Err(e))"). AWAIT hands this back as a
    /// value (§5.4 "作为返回值"), so §8.2 transparent propagation
    /// applies at the AWAIT call site.
    Err(Value),
    /// Host diagnostic raised inside the task body (e.g. E0020).
    /// AWAIT re-raises it (P7-C2-002 / plan §5.4). Distinct from
    /// [`TaskResult::Err`] so user ERR values and host diagnostics
    /// do not collapse into one channel.
    Failed(Box<WlwlError>),
}

// ───────────────────────────────────────────────────────────────────
// v0.9 Step 3 / ADR-0017 §3.1 / ADR-0019 §4.4.1 — WasmFX-style
// algebraic-effect tag dispatch.
//
// The runtime sees control-flow events as `Effect { tag, payload }`
// — the canonical algebraic-effect representation (Pretnar & Bauer
// 2015). WasmFX Phase 3 calls this `tag + payload`; Koka / OCaml 5
// effect systems call it `effect : Effect`. The legacy `Signal::Yield
// (YieldReason::*)` path is preserved for backward compatibility
// (every `Signal::Yield(YieldReason)` has a one-to-one mapping into
// `Effect`), but new code (Step 4 channel ops, Step 8 tag/payload
// cancel, ADR-0019 §4.4.3 MethodCall / PropAccess / ProtocolViolation)
// builds on `Effect` directly.
//
// See `docs/history/20260915-22.md` §0.5 + §3.1 + §3.2 + §4.4.1 +
// §4.4.4 for the design rationale.
// ───────────────────────────────────────────────────────────────────

/// Direction of a channel operation. Used by [`Effect::ChannelOp`]
/// and [`ChannelWaiter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// `CHANNEL_SEND(ch, v)` — sending a value into the channel.
    Send,
    /// `CHANNEL_RECV(ch)` — receiving a value from the channel.
    Recv,
}

/// One control-flow event in the algebraic-effect framing
/// (ADR-0019 §4.4.1).
///
/// `Effect` is the canonical internal control-flow event. Every
/// `Signal::Yield(YieldReason)` from the legacy plumbing has a
/// one-to-one mapping; new code (Step 4 channel ops, Step 8
/// tag/payload cancel, ADR-0019 §4.4.3 OOP variants) constructs
/// `Effect` directly. The `Scheduler::step` effect-handler loop
/// routes by [`Effect::tag`].
///
/// v0.9 ships only the three tags enumerated by ADR-0017 §3.1
/// (Yield / ChannelOp / Cancelled). Step 8 adds `reason: Dict` to
/// the Cancelled variant; ADR-0019 §4.4.3 / spec §16.4 add
/// `MethodCall` and `ProtocolViolation` as **reserved tags** for a future
/// effect-handler backend (D-4: 明文化,本版不产生;见 spec §17.4 末段).
#[derive(Debug, Clone)]
pub enum Effect {
    /// `perform Yield` — cooperative yield checkpoint. `explicit =
    /// true` corresponds to user `YIELD()`; `explicit = false` is
    /// reserved for runtime-injected yields (none in v0.9, but the
    /// field is here for future cancellation-yield symmetry per
    /// ADR-0019 §4.4.1 "indirect YIELD auto-suspends").
    Yield { explicit: bool },
    /// `perform ChannelOp` — synchronous channel SEND / BLOCK on a
    /// recv. `value` is `Some` for SEND (the value being pushed);
    /// `None` for RECV.
    ChannelOp {
        dir: Direction,
        channel: RcHandle,
        value: Option<Value>,
    },
    /// `raise Cancelled` — task cancellation. v0.9 ships the empty-
    /// payload variant; Step 8 (ADR-0019 §4.4.2) extends with
    /// `reason: Dict`.
    Cancelled,
    /// `perform MethodCall` — OOP method invocation event
    /// (spec §16.4). Reserved for the CALL_METHOD effect-handler
    /// path; not yet raised by the evaluator in v0.9.0.
    MethodCall {
        #[allow(dead_code)]
        method: String,
    },
    /// `raise ProtocolViolation` — session-type protocol miss
    /// (spec §16.4). Reserved; currently surfaced as E0050 / E0051.
    ProtocolViolation {
        #[allow(dead_code)]
        method: String,
    },
}

impl Effect {
    /// Extract the dispatch [`Tag`].
    pub fn tag(&self) -> Tag {
        match self {
            Effect::Yield { .. } => Tag::Yield,
            Effect::ChannelOp { .. } => Tag::ChannelOp,
            Effect::Cancelled => Tag::Cancelled,
            Effect::MethodCall { .. } => Tag::MethodCall,
            Effect::ProtocolViolation { .. } => Tag::ProtocolViolation,
        }
    }
}

/// One parked task on a channel's wait list (per plan §3.2 / §4.4.4).
///
/// Stored in `Channel::sender_waiters` or `Channel::receiver_waiters`
/// (existing infrastructure, see `channel.rs`). The `value` field is
/// `Some(_)` only for SEND waiters (the value they want to push); it
/// is `None` for RECV waiters (the value is unknown until paired with
/// a sender).
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelWaiter {
    pub task_id: TaskId,
    pub direction: Direction,
    pub value: Option<Value>,
}

/// What one step of the state-machine evaluator produces
/// (plan §5.1.1 pseudocode "match scheduler.step(task)").
///
/// Replaces the implicit "always Done" assumption of the recursive
/// `eval_expr`. At B5a-1 no real yield path exists yet, so callers
/// see `Done` for every input; B5b introduces yield points at
/// `YIELD()` / `AWAIT(child)` / `CHANNEL_RECV` / `CHANNEL_SEND`,
/// and `Blocked` once `CHANNEL_*` wait queues are wired up.
#[derive(Debug)]
pub enum StepResult {
    /// Evaluation completed with a value (OK or ERR propagated).
    /// The scheduler treats this as a terminal transition and
    /// moves the task from `Running` to `Done(value)` (plan
    /// §5.1.1 row "fn 返回").
    Done(crate::Value),
    /// The task yielded at a checkpoint. The yield reason tells
    /// the scheduler which wait list to put the task on. When the
    /// wait condition becomes ready, `Scheduler::wake_dependents`
    /// (or the equivalent for `YieldReason::Explicit`) re-enqueues
    /// the task. Plan §5.1.1 row "Running -- 用户代码 YIELD()" etc.
    Yield(YieldReason),
    /// The task is blocked on a resource wait (e.g. channel buf).
    /// Distinct from `Yield` because the scheduler treats blocked
    /// tasks differently from yielded ones: blocked tasks are NOT
    /// re-enqueued on the run_queue; they live on a resource wait
    /// list and only get woken by the matching wake event.
    /// Plan §5.1.1 pseudocode arm `StepResult::Blocked`.
    Blocked,
}

/// Stack-machine evaluation state (plan §5.1: "enum-driven stack
/// machine (`EvalState { Expr, ContStmt, pc }`)").
///
/// **NOT WIRED YET.** B5 will replace the recursive `eval_expr`
/// with a state-machine evaluator that returns one of these per
/// step. At B1 the enum exists only so [`TaskEntry`] can reference
/// the type and so reviewers see the planned shape.
///
/// `pc` semantics depend on the variant:
/// - `Expr(expr)` -- "evaluate this expression now"; `pc` is unused
///   at the top level, but compound expressions may need a `pc`
///   for sub-step bookkeeping.
/// - `ContStmt(stack)` -- resume with this continuation stack;
///   `pc` (encoded in the variant, not shown here for simplicity)
///   indexes the next continuation frame.
#[derive(Debug, Clone)]
pub enum EvalState {
    Expr(Box<Expr>),
    ContStmt(Vec<ContFrame>),
}

/// One continuation frame in the stack machine.
///
/// **Not yet populated.** B5 will introduce concrete frames as the
/// recursive eval gets rewritten; B1 keeps the placeholder so
/// [`EvalState::ContStmt`] has a meaningful payload type.
#[derive(Debug, Clone)]
pub enum ContFrame {
    /// Bind the just-returned value to a local name in the current
    /// scope (corresponds to the tail of `LET(name, <expr>)`).
    BindLocal(String),
    /// Move on to the next branch / next statement in a compound
    /// expression (sequence, IF, MATCH, etc.).
    Next,
}

/// One slot in the scheduler's task table.
///
/// Re-exported alias to the full [`crate::task::Task`] type that
/// was defined in B4; kept here so B1-era callers (e.g. tests)
/// that name `TaskEntry` keep working through B4 / B5. New code
/// should reference [`crate::task::Task`] directly.
pub type TaskEntry = crate::task::Task;

/// A scope: the lifetime container for tasks (plan §5.2 "Scope 是
/// Task 的容器").
///
/// Re-exported alias to [`crate::task::Scope`]; same migration
/// rationale as [`TaskEntry`].
pub type Scope = crate::task::Scope;

/// [B-6] **兜底臂的判据** —— 「**丢失的挂起信号**」。
///
/// ⇒ 任务体收尾时，outcome 带的是**任何** `Signal::Yield(_)` ⇒ 它的挂起理由
///   **没有**被任何 park 分支接住 ⇒ 挂起信号**丢了**。
///   ⇒ 任务**必须失败**，**绝不**悄悄 `Ok(NULL)`。
///
/// ⚠ **按「是不是 Yield」判，不按具体变体枚举** ⇒ 将来新增 `YieldReason`
///   变体（忘了加 park 分支 ⇒ 它会**静默**变成「任务完成、值为 NULL」）
///   也会被**抓住** —— 这正是这条判据的价值。
///
/// ⚠ `AwaitingChild` 由 `AWAIT` **内联**驱动（`wake_dependents`）⇒ 正常路径
///   **到不了**兜底臂；但它**也是** `Yield` ⇒ 判据**包含**它。
pub fn is_lost_suspend(signal: &Signal) -> bool {
    matches!(signal, Signal::Yield(_))
}

/// [B-6] 兜底臂对「任务体收尾时这个 outcome」的**处置**。
#[derive(Debug, Clone, PartialEq)]
pub enum TaskCompletion {
    /// 还有后续 segment ⇒ **重排队**继续跑（不是终态）。
    MoreSegments,
    /// 正常完成（终值就是它）。
    Complete(Value),
    /// **丢失的挂起信号** ⇒ 任务**失败**（**绝不** `Ok(NULL)`）。
    LostSuspend,
}

/// [B-6] 兜底臂的**判据** —— 任务体收尾时，这个 outcome 该怎么处置。
///
/// ⚠ `more_segments` = 「还有后续 segment 要跑」⇒ 那种情况**不是**终态。
///
/// ⇒ 这条判据是**兜底臂**唯一的入口 ⇒ 契约测试直接钉它（端到端跑不出这个
///   形状：当前**能**产生的 `YieldReason` 变体都有对应的 park 分支 ⇒ 兜底臂
///   只在「将来新增了变体却忘了加分支」时才会被走到）。
pub fn classify_task_completion(outcome: &Outcome, more_segments: bool) -> TaskCompletion {
    if is_lost_suspend(&outcome.signal) {
        return TaskCompletion::LostSuspend;
    }
    if more_segments {
        return TaskCompletion::MoreSegments;
    }
    TaskCompletion::Complete(outcome.value.clone())
}

// ───────────────────────────────────────────────────────────────────
// [W-30 / F-3] 任务快照 —— 运行期检视的**只读**数据形状。
//
// ⚠ **为什么快照住在这一层**：检视要回答三个问题 ——「任务挂在哪个挂起点」
//   「已运行时长」「任务树」—— 这三个读数**全都**只存在于调度器里
//   （`Task::state` / `Task::started_at_ms` / `Scope` 树）⇒ 快照必须从
//   **同一个**结构取，不能另建一套推导（否则两套数字会对不上）。
//
// ⚠ **为什么是纯数据**：`String` / `i64` / `bool` / `Vec` —— 没有 `Rc`、
//   没有求值器句柄 ⇒ 快照**可以**跨线程交给只读端点 ⇒ 端点线程**拿不到**
//   解释器 ⇒ 它**没有执行能力**（这是「只读」的结构性保证，不只是约定）。
// ───────────────────────────────────────────────────────────────────

/// 一个任务的**挂起点**（`TaskState::Suspended { reason }` 的可读投影）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuspendPoint {
    /// 挂起点的**种类**：`"yield"` / `"awaiting_child"` / `"channel_recv"` /
    /// `"channel_send"` / `"socket_ready"` / `"sleep_until"` / `"async_ready"`。
    pub kind: &'static str,
    /// 挂起点的**细节**（通道 id / socket id / 睡到几点 / 等的是哪个任务）。
    /// 没有细节可报时是 `None`。
    pub detail: Option<String>,
}

/// 把挂起理由投影成**可读**的挂起点。
///
/// ⚠ **穷举** `YieldReason` 的每个变体 —— 新增变体而忘了加这一臂 ⇒
///   编译不过（这正是我们要的：挂起点种类漏了一种，检视视图就会说谎）。
fn suspend_point_of(reason: &YieldReason) -> SuspendPoint {
    match reason {
        YieldReason::Explicit => SuspendPoint {
            kind: "yield",
            detail: None,
        },
        YieldReason::AwaitingChild(child) => SuspendPoint {
            kind: "awaiting_child",
            detail: Some(format!("task={}", child.0)),
        },
        YieldReason::ReceivingOn(ch) => SuspendPoint {
            kind: "channel_recv",
            detail: Some(format!("channel={}", ch.0)),
        },
        YieldReason::SendingOn(ch) => SuspendPoint {
            kind: "channel_send",
            detail: Some(format!("channel={}", ch.0)),
        },
        YieldReason::SocketReady(socket_id) => SuspendPoint {
            kind: "socket_ready",
            detail: Some(format!("socket={socket_id}")),
        },
        YieldReason::SleepUntil(at_ms) => SuspendPoint {
            kind: "sleep_until",
            detail: Some(format!("at_ms={at_ms}")),
        },
        YieldReason::AsyncReady(op_id) => SuspendPoint {
            kind: "async_ready",
            detail: Some(format!("op={op_id}")),
        },
    }
}

/// 一个任务的快照条目。
#[derive(Debug, Clone)]
pub struct TaskSnapshotEntry {
    /// 任务槽下标（= `TaskId.0`）。
    pub id: usize,
    /// 世代号（与 `Task::generation` 同值）—— 句柄是否过期的判据。
    pub generation: u64,
    /// 生命周期状态：`"pending"` / `"running"` / `"suspended"` / `"done"` /
    /// `"cancelled"`。
    pub state: &'static str,
    /// **挂在哪个挂起点** —— 只有 `suspended` 才有值。
    pub suspend_point: Option<SuspendPoint>,
    /// 父作用域 id（任务的父子关系住在**作用域**上，见 `Task::parent_scope`）。
    pub parent_scope: usize,
    /// 任务开始存在的时刻（绝对单调毫秒）。
    pub started_at_ms: i64,
    /// **已运行时长**（毫秒）= 快照时刻 − `started_at_ms`。
    pub elapsed_ms: i64,
    /// 绝对截止时间（毫秒）—— 没有截止时间是 `None`。
    pub deadline_ms: Option<i64>,
    /// 有没有人在等它（`AWAIT` 驱动中 ⇒ 在 `awaiting_targets` 里）。
    pub awaited: bool,
    /// 有没有挂着取消请求。
    pub cancel_requested: bool,
}

/// 一个作用域的快照条目 —— **任务树的节点**。
///
/// ⚠ 仓里**没有**「谁 spawn 了谁」的记录（`Task` 只有 `parent_scope`）⇒
///   任务树 = **作用域树** + 每个作用域上挂着的任务 ⇒ 不另建一套父子表。
#[derive(Debug, Clone)]
pub struct ScopeSnapshotEntry {
    pub id: usize,
    /// 父作用域 id（根作用域是 `None`）。
    pub parent: Option<usize>,
    /// 直接挂在该作用域上的任务 id（**直属**，不含子树）。
    pub task_ids: Vec<usize>,
    pub cancelled: bool,
}

/// 调度器的**只读**快照。
#[derive(Debug, Clone)]
pub struct TaskSnapshot {
    /// 快照时刻（绝对单调毫秒，与 `deadline_ms` / `SleepUntil` 同域）。
    pub now_ms: i64,
    pub tasks: Vec<TaskSnapshotEntry>,
    pub scopes: Vec<ScopeSnapshotEntry>,
}

impl TaskSnapshot {
    /// 空快照 —— 「还没有任何任务」。
    ///
    /// [W-30 / F-3] 端点刚起来、调度器还没发生过任何一次状态迁移时，
    /// 检视槽里就是 `None` ⇒ 端点用这个空快照作答（而不是报错：端点能答，
    /// 只是此刻没有任务）。
    pub fn empty() -> Self {
        TaskSnapshot {
            now_ms: wlwl_value::real_mono_ms(),
            tasks: Vec::new(),
            scopes: Vec::new(),
        }
    }
}

/// The scheduler itself (plan §5.1 + §5.1.1 loop pseudo-code).
///
/// B5b wires the run-queue bookkeeping. Task *execution* stays on
/// `Evaluator::run_one_task` (it needs `invoke_closure`); this type
/// owns ids, generations, wait lists, and the queue.
#[derive(Debug)]
pub struct Scheduler {
    pub tasks: Vec<TaskEntry>,
    pub scopes: Vec<Scope>,
    pub run_queue: VecDeque<TaskId>,
    pub next_generation: u64,
    /// Innermost active scope (B5b). SPAWN registers children here;
    /// SCOPE pushes/pops. Root scope id 0 always exists.
    pub current_scope: Option<ScopeId>,
    /// [v0.7 Phase D-A] Channel slots, one per `CHANNEL_NEW(buf)`.
    /// Empty at construction; slots are added by `CHANNEL_NEW` (D-B)
    /// and force-closed / bumped-generation by the leak detector (D-D).
    pub channels: Vec<crate::channel::Channel>,
    /// [v0.7 Phase D-A] Monotonic counter used to mint generation
    /// values for channel handles. Bumped by `CHANNEL_NEW` on
    /// allocation and again on scope-exit force-close (D-D).
    pub next_channel_generation: u64,
    /// [项目扩展 / G-02] 挂在 socket 上的等待者：**socket id → 任务**。
    ///
    /// ⚠ 这是「可挂起的 I/O 等待」的落点：原生成员（`wlwl-std`）**不能**碰调度器
    ///   （解释器的值模型是 `Rc`，不是 `Send`）⇒ 宿主 I/O 线程只能把「就绪」推进
    ///   就绪队列，由**解释器线程**取走并在这里唤醒任务。
    pub socket_waiters: std::collections::HashMap<i64, Vec<TaskId>>,
    /// [项目扩展 / B-5] 挂在**异步出站操作**上的等待者：**操作 id → 任务**。
    ///
    /// ⚠ 与 [`Scheduler::socket_waiters`] **并排但独立**：本表**不**动那张表，
    ///   两条等待路径互不干扰。
    /// ⚠ **唤醒语义与 socket 那条不同**（这是**故意的**）：
    ///   - socket 就绪是「**一次事件只够一个消费者**」⇒ B-2 把它改成
    ///     「只唤醒队首一个」（惊群）；
    ///   - 异步操作的产物是**存在槽里、谁都能取**的 ⇒ 唤醒**全部**等待者
    ///     **不会**产生「落选者拿到空值」那种坏形态。
    ///
    /// ⚠ 与 socket 等待同源：宿主（`wlwl-std`）的**工作线程**只能把「就绪」
    ///   推进就绪集合，**不能**直接碰调度器（解释器的值模型是 `Rc`，不是
    ///   `Send`）⇒ 由**解释器线程**在这里唤醒任务。
    pub async_waiters: std::collections::HashMap<i64, Vec<TaskId>>,
    /// [2026-10-25 / 审计 N3] **已到达、但当时没有等待者**的就绪事件。
    ///
    /// ⚠ 起因：宿主 I/O 线程推进就绪队列的时刻，与解释器侧「把任务挂到
    ///   那个 socket 上」的时刻之间有一个窗口 ⇒ 事件可能**先到**。
    ///   此前那次 `take_ready()` 会把它**排干丢掉** ⇒ 下一次 park 只能等
    ///   **下一次**推送（对监听 socket 而言 = 「下一个连接」）⇒ 表现为
    ///   「偶发卡住一个连接」。
    /// ⇒ 现在**不丢**：没有等待者时记在这里；`park_for_socket` 时若命中，
    ///   **立刻**唤醒那个任务（等待立即结束，不白等一个轮询周期）。
    pub pending_ready: std::collections::HashSet<i64>,
    /// [G-24] 正被某个 `AWAIT` 驱动的任务（`run_until_done` 的目标）。
    ///
    /// ⚠ 用来区分两种失败：**有人在等**（⇒ `AWAIT` 会把它重新抛出来，失败是
    ///   「被认领」的）与**没人管**（fire-and-forget ⇒ 失败会无声无息地消失）。
    pub awaiting_targets: std::collections::HashSet<TaskId>,
    /// [W-30 / F-3] **运行期检视槽**（可选）。
    ///
    /// 非 `None` 时，每次任务状态迁移都会把一份**纯数据**快照推进这个槽，
    /// 供只读的检视端点读取（见 `publish_inspect_snapshot`）。
    ///
    /// ⚠ 默认 `None` ⇒ **零开销**：普通程序完全不受影响（不会有人去克隆快照）。
    /// ⚠ 槽里只有**纯数据** ⇒ 端点线程**拿不到**求值器 ⇒ 它**没有执行能力**。
    pub inspect_slot: Option<std::sync::Arc<std::sync::Mutex<Option<TaskSnapshot>>>>,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl Scheduler {
    /// Create an empty scheduler with a root scope (id 0).
    pub fn new() -> Self {
        let mut s = Self {
            tasks: Vec::new(),
            scopes: Vec::new(),
            run_queue: VecDeque::new(),
            next_generation: 0,
            current_scope: None,
            channels: Vec::new(),
            next_channel_generation: 0,
            socket_waiters: std::collections::HashMap::new(),
            async_waiters: std::collections::HashMap::new(),
            pending_ready: std::collections::HashSet::new(),
            awaiting_targets: std::collections::HashSet::new(),
            // ⚠ [W-30 / F-3] 默认**不装**检视槽 ⇒ 普通程序零开销。
            inspect_slot: None,
        };
        s.scopes.push(Scope::new(ScopeId(0), None));
        s.current_scope = Some(ScopeId(0));
        s
    }

    // ── [W-30 / F-3] 运行期检视（只读）─────────────────────────────────

    /// 取一份**只读**的任务快照。
    ///
    /// ⚠ 这份快照是**纯数据**（`String` / `i64` / `bool` / `Vec`）⇒ 它可以
    ///   跨线程交给一个**拿不到求值器**的只读端点 ⇒ 端点**没有执行能力**
    ///   （结构上的保证，不是约定）。
    ///
    /// ⚠ 「已运行时长」= `now_ms − started_at_ms`，两个量**同一个时钟域**
    ///   （绝对单调毫秒）⇒ 差值有意义。墙钟会被系统时间调整打断 ⇒ 不用。
    pub fn task_snapshot(&self) -> TaskSnapshot {
        let now_ms = wlwl_value::real_mono_ms();
        let tasks: Vec<TaskSnapshotEntry> = self
            .tasks
            .iter()
            .enumerate()
            .map(|(idx, t)| {
                let (state, suspend_point) = match &t.state {
                    TaskState::Pending => ("pending", None),
                    TaskState::Running => ("running", None),
                    TaskState::Suspended { reason, .. } => {
                        ("suspended", Some(suspend_point_of(reason)))
                    }
                    TaskState::Done(_) => ("done", None),
                    TaskState::Cancelled => ("cancelled", None),
                };
                TaskSnapshotEntry {
                    id: idx,
                    generation: t.generation,
                    state,
                    suspend_point,
                    parent_scope: t.parent_scope.0,
                    started_at_ms: t.started_at_ms,
                    elapsed_ms: now_ms.saturating_sub(t.started_at_ms),
                    deadline_ms: t.deadline_ms,
                    awaited: self.awaiting_targets.contains(&TaskId(idx)),
                    cancel_requested: t.cancel_requested,
                }
            })
            .collect();
        let scopes: Vec<ScopeSnapshotEntry> = self
            .scopes
            .iter()
            .enumerate()
            .map(|(idx, sc)| ScopeSnapshotEntry {
                id: idx,
                parent: sc.parent.map(|p| p.0),
                task_ids: sc.tasks.iter().map(|h| h.id.0).collect(),
                cancelled: sc.cancelled,
            })
            .collect();
        TaskSnapshot {
            now_ms,
            tasks,
            scopes,
        }
    }

    /// 把当前任务表推进检视槽（若装了槽）。
    ///
    /// ⚠ **拿不到锁也继续跑**：检视是**旁路**能力 ⇒ 绝不能因为它把解释器带崩
    ///   （锁中毒就取内层值，不 panic）。
    /// ⚠ 装了槽才有开销 ⇒ 普通程序（没装槽）**零成本**。
    pub fn publish_inspect_snapshot(&self) {
        let Some(slot) = self.inspect_slot.as_ref() else {
            return;
        };
        let snapshot = self.task_snapshot();
        let mut guard = match slot.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = Some(snapshot);
    }

    /// [v0.7 Phase C2] Allocate the next `TaskId` without pushing a
    /// task entry. Use this when the caller wants to construct the
    /// full `Task` value (with body, env, etc.) before
    /// committing it to `self.tasks` via `push_task`.
    pub fn next_task_id(&self) -> TaskId {
        TaskId(self.tasks.len())
    }

    /// [v0.7 Phase C2] Read the current generation counter
    /// WITHOUT bumping it. Pairs with `bump_generation` below.
    pub fn next_generation(&self) -> u64 {
        self.next_generation
    }

    /// [v0.7 Phase C2] Take the current generation counter, then
    /// increment to the next. Returns the PRE-BUMP value (which
    /// becomes the new handle's `generation`).
    pub fn bump_generation(&mut self) -> u64 {
        let g = self.next_generation;
        self.next_generation = self.next_generation.wrapping_add(1);
        g
    }

    /// [v0.7 Phase C2] Push a fully-constructed `Task` into the
    /// scheduler's task table.
    ///
    /// [SR-040] **已取消的作用域里 `SPAWN` 出来的新任务继承取消。**
    ///
    /// ⚠ 依据:并发册 §17.1「子任务寿命不超过词法 `SCOPE`」+ §17.3 的
    ///   「取消自顶向下传播」—— 作用域被取消之后,它里面**新**生的子任务
    ///   必须也是「已取消」的,否则取消可以被「先取消、再 spawn」躲开。
    ///
    /// ⚠ **为什么落在这里(而不是 `Scope::register_task` 的调用点)**:
    ///   `SPAWN` 的求值侧(`lib.rs` 的 `builtin_spawn`)把新任务登记到当前
    ///   作用域(`Scope::register_task`),那个函数**返回**「登记时作用域是否
    ///   已被取消」(`was_cancelled`)—— 但返回值被丢弃了 ⇒ 取消**没**继承。
    ///   `lib.rs` 那一侧由并行改动独占 ⇒ 这里在**同一个作用域状态**上把
    ///   这件事补上:登记用的作用域就是 `current_scope`,两条路径读的是同一
    ///   个 `Scope::cancelled` 标志 ⇒ 读数一致。
    ///
    /// ⚠ 只置**取消标志**(`cancel_requested`),不直接置终态:新任务还没开跑,
    ///   它的第一个检查点就是 `run_one_task` 的入口 ⇒ 那里会把它转成
    ///   `Cancelled` 并唤醒依赖者(与 `request_task_cancel` 的口径一致)。
    pub fn push_task(&mut self, task: TaskEntry) {
        let mut task = task;
        // ⚠ 读的是**登记用的那个**作用域(`current_scope`):`SPAWN` 的登记与
        //   `parent_scope` 取的是同一个作用域(`lib.rs`:
        //   `current_scope.unwrap_or(ScopeId(0))`)。
        let scope_cancelled = self
            .current_scope
            .and_then(|sid| self.scopes.get(sid.0))
            .map(|s| s.cancelled)
            .unwrap_or(false);
        if scope_cancelled {
            task.cancel_requested = true;
        }
        self.tasks.push(task);
    }

    /// [B5b phase] Enqueue a task for execution (FIFO, no duplicates).
    pub fn enqueue(&mut self, id: TaskId) {
        if !self.run_queue.contains(&id) {
            self.run_queue.push_back(id);
        }
    }

    /// [B5b phase] Pop the next runnable task id.
    pub fn take_next(&mut self) -> Option<TaskId> {
        self.run_queue.pop_front()
    }

    /// [B5b phase] True when the task has reached a terminal state.
    pub fn is_terminal(&self, id: TaskId) -> bool {
        matches!(
            self.tasks.get(id.0).map(|t| &t.state),
            Some(TaskState::Done(_)) | Some(TaskState::Cancelled)
        )
    }

    /// [B5b phase] Mark Running and return `(body, env)` for execution.
    /// Returns `None` if the id is unknown, already terminal, or
    /// **Suspended** (parked on a channel op / scope cancel / awaiting
    /// child) — v0.9 Step 4 fix: a Suspended task is NOT
    /// automatically re-runnable; only an explicit wake (e.g.
    /// `wake_channel_op_waiter`, `cancel_suspended_task`,
    /// `wake_dependents`) transitions it back to `Pending`, at which
    /// point `enqueue` puts it back in the run queue. Without this
    /// guard, `scheduler_run_until_done`'s re-enqueue loop would
    /// call `run_one_task` on a parked task every iteration,
    /// re-evaluating the body and re-parking — an infinite loop.
    pub fn begin_run(&mut self, id: TaskId) -> Option<(Value, crate::Env)> {
        let task = self.tasks.get(id.0)?;
        if matches!(
            task.state,
            TaskState::Done(_) | TaskState::Cancelled | TaskState::Suspended { .. }
        ) {
            return None;
        }
        let body = task.body.clone();
        let env = task.env.clone();
        if let Some(t) = self.tasks.get_mut(id.0) {
            t.state = TaskState::Running;
        }
        // [W-30 / F-3] 任务转「运行中」⇒ 推进一份只读快照（检视槽没装时是空操作）。
        self.publish_inspect_snapshot();
        Some((body, env))
    }

    /// [B5b phase] Store a terminal result and wake AWAIT waiters.
    pub fn complete(&mut self, id: TaskId, result: TaskResult) {
        if let Some(t) = self.tasks.get_mut(id.0) {
            t.state = TaskState::Done(Box::new(result));
        }
        self.wake_dependents(id);
        // [W-30 / F-3] 任务终态 ⇒ 推进只读快照。
        self.publish_inspect_snapshot();
    }

    /// [B5b phase] Step one task. Execution lives on `Evaluator`; this
    /// bookkeeping helper only dequeues + marks. Prefer
    /// `Evaluator::run_one_task`.
    pub fn step(&mut self, task_id: TaskId) -> Option<()> {
        self.enqueue(task_id);
        Some(())
    }

    /// [B5b phase] Drain the run queue (plan §5.1.1 loop). Does not
    /// execute bodies — `Evaluator::scheduler_run_until_idle` does.
    pub fn drain_queue(&mut self) -> Vec<TaskId> {
        self.run_queue.drain(..).collect()
    }

    /// [B5b phase] Run until the run queue is empty (queue bookkeeping).
    pub fn run_until_idle(&mut self) {
        self.run_queue.clear();
    }

    /// [B5b phase] Dispatch pending cancellations to tasks that have not
    /// yet observed them. Phase F fills in the real signal; at B5b
    /// this is a no-op beyond dropping Cancelled tasks from the
    /// queue.
    pub fn dispatch_cancellations(&mut self) {
        self.run_queue.retain(|id| {
            !matches!(
                self.tasks.get(id.0).map(|t| &t.state),
                Some(TaskState::Cancelled)
            )
        });
    }

    /// [SR-014 修复 / 并发册 §17.8 + 附录 H.4.3] **扫描待取消标记**。
    ///
    /// §17.8 逐字：「取消扫描 | 每轮调度前扫描待取消标记,把对应任务置为已取消
    /// 并清空其等待登记」。
    ///
    /// H.4.3 逐字：「…**或调度器的取消扫描扫到 τ 的待取消标记(§17.8)** ⇒
    /// 结论 `C' = C[ τ.state := cancelled ]`；若 τ 停泊在通道 `ch` 上,清空它的
    /// 等待登记；若 τ 挂在宿主等待上,清空它的宿主等待登记」。
    ///
    /// ## 覆盖范围（**只**这两类停泊 —— H.4.3 写明的清理范围）
    ///
    /// * **通道停泊**：`Suspended { ReceivingOn | SendingOn }`
    ///   ⇒ 清掉该通道的等待方名单（send / recv 两侧）⇒ 置 `Cancelled`；
    /// * **宿主等待**（§17.0「原生成员等待 socket / 定时器」）：
    ///   `Suspended { SocketReady | AsyncReady | SleepUntil }`
    ///   ⇒ 清掉宿主等待登记 ⇒ 置 `Cancelled`。
    ///
    /// ## **不**碰的形态
    ///
    /// * `AwaitingChild`（等子任务）—— X-02a / X-02b 钉着「**恢复后**读到
    ///   `TASK_IS_CANCELLED()` = 1」⇒ 那次取消**必须**由它**自己**恢复后的
    ///   检查点观察 ⇒ 扫描**不得**提前把它打成终态（提前 ⇒ 父任务读到的是
    ///   `ERR(Cancelled)` 而不是「子任务自己观察到取消」）。
    /// * `Explicit`（`YIELD()`）/ `CancellationCheck` —— 纯让步，**没有**等待
    ///   登记可清。
    /// * `Pending` / `Running` —— 走**检查点**路径（`run_one_task` 的入口）
    ///   ⇒ 那里已经把 `cancel_requested` 变成终态了。
    ///
    /// ## SHIELD 推迟的目标**天然**不受影响
    ///
    /// `ShieldPolicy::Deferrable` 那条分支只写 `shield_pending_cancel` /
    /// `shield_pending_reason`，**从不**置 `cancel_requested`
    /// ⇒ 扫描看不见它（`request_task_cancel_with_reason_policy` 的实现）。
    ///
    /// ## 返回值
    ///
    /// 本轮**被置为 `Cancelled`** 的任务 id 列表（供调用方判断「有没有进展」）。
    pub fn scan_pending_cancellations(&mut self) -> Vec<crate::runtime::TaskId> {
        // 候选 = 「已置取消标志 + 未终态 + 正停泊」。
        let candidates: Vec<TaskId> = self
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.cancel_requested
                    && !matches!(t.state, TaskState::Done(_) | TaskState::Cancelled)
                    && matches!(t.state, TaskState::Suspended { .. })
            })
            .map(|(i, _)| TaskId(i))
            .collect();
        let mut cancelled: Vec<TaskId> = Vec::new();
        for id in candidates {
            // ⚠ **只处理「通道停泊」与「宿主等待」两类**（H.4.3 的清理范围）。
            //   `AwaitingChild` / `Explicit` / `CancellationCheck` **不动**
            //   （见本函数的文档：X-02a / X-02b 钉着「恢复后自己观察取消」）。
            let ch_wait = match self.tasks.get(id.0).map(|t| &t.state) {
                Some(TaskState::Suspended {
                    reason: YieldReason::ReceivingOn(ch),
                    ..
                }) => Some((*ch, Direction::Recv)),
                Some(TaskState::Suspended {
                    reason: YieldReason::SendingOn(ch),
                    ..
                }) => Some((*ch, Direction::Send)),
                Some(TaskState::Suspended {
                    reason:
                        YieldReason::SocketReady(_)
                        | YieldReason::AsyncReady(_)
                        | YieldReason::SleepUntil(_),
                    ..
                }) => None,
                _ => continue,
            };
            // ① 通道停泊 ⇒ **先清通道等待登记**（H.4.3）：
            //    `K[ch].sendWait := K[ch].sendWait \ [τ]`（recv 侧同理）。
            if let Some((ch, dir)) = ch_wait {
                if let Some(c) = self.channels.get_mut(ch.0) {
                    c.remove_waiter(id, dir);
                }
            }
            // ② 宿主等待（socket / async / 定时器）⇒ 由 `cancel_suspended_task`
            //    自己清那三张登记；③ 置终态 + 出队 + `wake_dependents`。
            if self.cancel_suspended_task(id) {
                cancelled.push(id);
            }
        }
        // ⚠ `dispatch_cancellations` 的语义（把已 `Cancelled` 的任务从运行队列
        //   里摘掉）**保留**：扫描顺手做掉 ⇒ 调用方不必再单独调一次。
        self.dispatch_cancellations();
        cancelled
    }

    /// [B5b phase] Re-enqueue tasks that were suspended on
    /// `finished_task_id` (AWAIT waiters). Waiters are recorded in
    /// `YieldReason::AwaitingChild`; at B5b AWAIT drives the loop
    /// inline so the waiter list is usually empty.
    pub fn wake_dependents(&mut self, finished_task_id: TaskId) {
        let mut to_wake = Vec::new();
        for (idx, t) in self.tasks.iter().enumerate() {
            if matches!(
                &t.state,
                TaskState::Suspended {
                    reason: YieldReason::AwaitingChild(child),
                    ..
                } if *child == finished_task_id
            ) {
                to_wake.push(TaskId(idx));
            }
        }
        for id in to_wake {
            if let Some(t) = self.tasks.get_mut(id.0) {
                t.state = TaskState::Pending;
            }
            self.enqueue(id);
        }
        // [W-30 / F-3] 挂起点解除 ⇒ 推进只读快照。
        self.publish_inspect_snapshot();
    }

    /// [B5b phase] True when any registered task is still non-terminal.
    pub fn has_outstanding(&self) -> bool {
        self.tasks
            .iter()
            .any(|t| !matches!(t.state, TaskState::Done(_) | TaskState::Cancelled))
    }

    /// [B-7] 有没有**在途**（正在跑 / 挂在等待上）的任务？
    ///
    /// ⚠ 「在途」= **正在跑**或**挂在**某个等待上 —— 排队（`Pending`）的
    ///   **不算**（那是「还没接的活」，不是「在途请求」）。
    ///
    /// ⇒ 优雅停机的「等在途请求」那一步用的就是它。
    pub fn has_inflight_tasks(&self) -> bool {
        self.tasks
            .iter()
            .any(|t| matches!(t.state, TaskState::Running | TaskState::Suspended { .. }))
    }

    /// [B-7] 请求取消**所有排队中**（`Pending`）的任务 ⇒ 返回被请求的个数。
    ///
    /// ⚠ 只置 `cancel_requested`（**不**直接改状态）—— 与既有的取消通路同款
    ///   ⇒ 任务在**下一个检查点**（`run_one_task` 的入口）看到它 ⇒ 取消语义
    ///   与 `TASK_CANCEL` 一致（`AWAIT` 拿到 `ERR(Cancelled)`）。
    ///
    /// ⚠ **不**碰已经在跑 / 已经挂着的任务 —— 那些是「在途请求」，要等它们
    ///   自己收尾（优雅停机的「等在途请求」那一步）。
    pub fn request_cancel_pending(&mut self) -> usize {
        let mut n = 0usize;
        for t in self.tasks.iter_mut() {
            if matches!(t.state, TaskState::Pending) && !t.cancel_requested {
                t.cancel_requested = true;
                n += 1;
            }
        }
        n
    }

    /// [v0.7 Phase E-B] Advisory cancellation for one task. Returns
    /// `true` if the flag was set on a live (non-terminal) task;
    /// `false` if the handle is stale / out-of-range / already
    /// terminal.
    ///
    /// Per plan §3 F4 + F7: cancellation itself does NOT produce an
    /// ERR. The task observes the flag at its next checkpoint (YIELD
    /// / TASK_IS_CANCELLED / channel blocking op); a purely-
    /// synchronous body runs to completion first (P7-E3-001).
    ///
    /// The target's `state` is not changed here; only `cancel_requested`
    /// is set, and if the task is parked (`Pending` not yet started)
    /// it is re-enqueued so `run_one_task` will see the flag at
    /// entry. Suspended tasks are left in their wait list — they
    /// will pick up the flag when the wait condition resolves.
    pub fn request_task_cancel(&mut self, handle: TaskHandle) -> bool {
        self.request_task_cancel_with_reason(handle, None)
    }

    /// [v0.9 Step 8 / plan §4.4.2 / ADR-0019 §4.4.2] Tag/payload
    /// cancellation. Same as `request_task_cancel` but records a
    /// `reason` DICT on the task. First non-None reason wins (FIFO
    /// observation order via `Task::merge_cancel_reason`); the
    /// reason surfaces as `payload.reason` on the `Cancelled`
    /// `Value::Err` returned by `AWAIT(h)`.
    /// [X-02b / S1] Tag/payload cancellation with a **shield policy**.
    ///
    /// Same as `request_task_cancel_with_reason` but records a
    /// `reason` DICT on the task. First non-None reason wins (FIFO
    /// observation order via `Task::merge_cancel_reason`); the
    /// reason surfaces as `payload.reason` on the `Cancelled`
    /// `Value::Err` returned by `AWAIT(h)`.
    pub fn request_task_cancel_with_reason(
        &mut self,
        handle: TaskHandle,
        reason: Option<Value>,
    ) -> bool {
        self.request_task_cancel_with_reason_policy(handle, reason, ShieldPolicy::Deferrable)
    }

    /// [X-02b / S1] 同上,但带**屏蔽策略**。
    ///
    /// `Deferrable`(默认):目标**当前在 `SHIELD` 块内**
    /// (`Task::shield_depth > 0`)⇒ 取消**记进该目标自己的**待发槽
    /// (`shield_pending_cancel` / `shield_pending_reason`),**不**置
    /// `cancel_requested` ⇒ 它在**自己的**屏蔽块退出时才生效(释放点 =
    /// `Evaluator::shield_exit`)。
    ///
    /// `Bypass`:**豁免**屏蔽 —— 无视目标的屏蔽状态,立即置
    /// `cancel_requested`。只给**硬清理**路径用(作用域退出)。
    ///
    /// 依据:规范并发册 §17.3「`SHIELD(fn)`: 调用 `fn` 并**屏蔽屏蔽块内
    /// 收到的取消请求**」⇒ 判定按**目标**的状态(§6.7 的 S1)。
    pub fn request_task_cancel_with_reason_policy(
        &mut self,
        handle: TaskHandle,
        reason: Option<Value>,
        policy: ShieldPolicy,
    ) -> bool {
        // Decide whether the target is a live, non-terminal task and
        // whether it is currently Pending (so we should re-enqueue).
        // Snapshot the inputs without holding the borrow across the
        // mutating tail (the borrow checker would reject enqueue
        // otherwise).
        let needs_enqueue = match self.tasks.get(handle.id.0) {
            Some(t) if t.id == handle.id && t.generation == handle.generation => {
                !matches!(t.state, TaskState::Done(_) | TaskState::Cancelled)
                    && matches!(t.state, TaskState::Pending)
            }
            _ => return false,
        };
        let alive = match self.tasks.get(handle.id.0) {
            Some(t) => {
                t.id == handle.id
                    && t.generation == handle.generation
                    && !matches!(t.state, TaskState::Done(_) | TaskState::Cancelled)
            }
            None => false,
        };
        if !alive {
            return false;
        }
        if let Some(t) = self.tasks.get_mut(handle.id.0) {
            if policy == ShieldPolicy::Deferrable && t.shield_depth > 0 {
                // [X-02b / S1] 推迟:记进**该目标**的待发槽 —— 不置
                // `cancel_requested` ⇒ 目标在自己的屏蔽块退出前读不到取消。
                t.shield_pending_cancel = true;
                t.shield_pending_reason = reason;
            } else {
                t.cancel_requested = true;
                t.merge_cancel_reason(reason);
            }
        }
        if needs_enqueue {
            self.enqueue(handle.id);
        }
        true
    }

    /// [X-02b / S4 + X-24] 作用域退出时的**硬清理** —— **豁免** `SHIELD` 的推迟,
    /// 覆盖**所有**仍非终态的子任务。
    ///
    /// 规范并发册 §17.1:「子任务寿命**不超过**词法 `SCOPE`」+「`SCOPE` 返回前
    /// **必须**等待其子任务结束」⇒ 作用域退出时仍非终态的子任务必须收尾。
    ///
    /// [X-24] 范围是**全部**非终态 —— 包括停在**通道**上、既没被取消也不在
    /// 屏蔽块内的子任务(例如停在**外层作用域**的通道上、本作用域无法强关唤醒
    /// 的)。⚠ 此前刻意收窄到「屏蔽块内 / 已被请求取消」两类 ⇒ 通道停泊那一支
    /// 活过 `SCOPE` ⇒ 违 §17.1。
    ///
    /// ⚠ 本作用域**自己**的通道上的停泊方已由 `pop_scope` 先唤醒、重跑完
    /// (§17.2.3 的 E0054 / ChannelClosed)后再进到这里 ⇒ 到这一步仍非终态的
    /// 只会是「别的通道上停泊 / 仍被屏蔽」等**收不到唤醒**的形态。
    ///
    /// 返回被硬清理的任务数。
    pub fn force_cancel_scope_children(&mut self, scope_id: crate::runtime::ScopeId) -> usize {
        let handles: Vec<TaskHandle> = match self.scopes.get(scope_id.0) {
            Some(s) => s.tasks.clone(),
            None => return 0,
        };
        let mut forced = 0usize;
        for h in handles {
            let needs_force = match self.tasks.get(h.id.0) {
                Some(t) => {
                    t.id == h.id
                        && t.generation == h.generation
                        && !matches!(t.state, TaskState::Done(_) | TaskState::Cancelled)
                }
                None => false,
            };
            if !needs_force {
                continue;
            }
            // Suspended ⇒ 转 `Cancelled`(并唤醒依赖者);其余非终态 ⇒ 置标志
            // + 转 `Cancelled`。
            let suspended = matches!(
                self.tasks.get(h.id.0).map(|t| &t.state),
                Some(TaskState::Suspended { .. })
            );
            if suspended {
                if self.cancel_suspended_task(h.id) {
                    forced += 1;
                }
            } else {
                if let Some(t) = self.tasks.get_mut(h.id.0) {
                    t.cancel_requested = true;
                    t.state = TaskState::Cancelled;
                    forced += 1;
                }
                // [SR-041] **非停泊分支也要唤醒依赖者**(`AWAIT` 等待者)。
                //
                // ⚠ 停泊那一支走 `cancel_suspended_task`,它内部会
                //   `wake_dependents`;这一支自己把状态置成了终态
                //   (`Cancelled`)⇒ 等待它的人(`Suspended { AwaitingChild }`)
                //   必须由这里唤醒 —— 否则 `AWAIT` 永远等不到结果。
                //
                // ⚠ **当前不可达**:作用域退出的排干是**两轮**的(第一轮
                //   `scan_pending_cancellations` 已经把停泊的转成终态)⇒
                //   走到这里的任务已经不是停泊态。本行是**防御性**的:
                //   将来若排干顺序变了(只剩一轮),这一支就是唯一的唤醒点。
                self.wake_dependents(h.id);
            }
        }
        forced
    }

    /// [v0.7 Phase E-B / E3] Cancel every direct child task in
    /// `scope_id` (excluding `exclude`, if provided). Used by:
    ///
    /// - `TASK_CANCEL_PARENT()` from inside a task body (excludes
    ///   self so the caller can decide separately whether to mark
    ///   itself).
    /// - SCOPE sibling cancellation when any sibling terminates
    ///   with `Done(Err(_))` / `Failed(_)`: the SCOPE iterates
    ///   `Scope.tasks` and calls this with the dying sibling as
    ///   `exclude`. Surviving siblings observe the flag at their
    ///   next checkpoint (per plan §5.4.1 row "scope fn 取消该 task").
    ///
    /// Returns the number of tasks whose flag was set (for tests).
    pub fn cancel_siblings_in_scope(
        &mut self,
        scope_id: crate::runtime::ScopeId,
        exclude: Option<TaskId>,
    ) -> usize {
        self.cancel_siblings_in_scope_with_reason(scope_id, exclude, None)
    }

    /// [v0.9 Step 8 / plan §4.4.2] Same as
    /// `cancel_siblings_in_scope` but records `reason` on every
    /// targeted task (first non-None reason wins per
    /// `Task::merge_cancel_reason`).
    pub fn cancel_siblings_in_scope_with_reason(
        &mut self,
        scope_id: crate::runtime::ScopeId,
        exclude: Option<TaskId>,
        reason: Option<Value>,
    ) -> usize {
        let handles: Vec<TaskHandle> = match self.scopes.get(scope_id.0) {
            Some(s) => s.tasks.clone(),
            None => return 0,
        };
        let mut applied = 0usize;
        for h in handles {
            if Some(h.id) == exclude {
                continue;
            }
            if self.request_task_cancel_with_reason(h, reason.clone()) {
                applied += 1;
            }
        }
        applied
    }

    /// [v0.7 Phase F-A / plan §3 F3] Top-down cancellation
    /// propagation across a scope subtree. Marks `scope_id`
    /// itself + every descendant scope as `cancelled = true`,
    /// and requests cancel on every direct child task in each
    /// of those scopes.
    ///
    /// Plan §3 F3: "取消自顶向下传播;子 scope 可独立取消". The
    /// "可独立取消" half is satisfied by the existing
    /// `cancel_siblings_in_scope` path (E-B-1) and `TASK_CANCEL`
    /// (E-B-1) — a sub-scope can be cancelled without cancelling
    /// the parent. The "top-down propagation" half is this
    /// function: when a parent scope is cancelled, descendants
    /// observe the cancellation.
    ///
    /// Returns the number of tasks whose cancel flag was set
    /// (for tests + bookkeeping).
    pub fn cancel_scope_subtree(&mut self, scope_id: crate::runtime::ScopeId) -> usize {
        self.cancel_scope_subtree_with_reason(scope_id, None)
    }

    /// [v0.9 Step 8 / plan §4.4.2 / ADR-0019 §4.4.2] Same as
    /// `cancel_scope_subtree` but records `reason` on every targeted
    /// task (first non-None reason wins per
    /// `Task::merge_cancel_reason`).
    pub fn cancel_scope_subtree_with_reason(
        &mut self,
        scope_id: crate::runtime::ScopeId,
        reason: Option<Value>,
    ) -> usize {
        // Collect the set of scopes to walk: scope_id itself +
        // every descendant. We compute the descendant list first
        // because the second loop borrows self.scopes mutably per
        // scope id and would conflict with a self-recursive walk.
        let mut to_visit: Vec<ScopeId> = vec![scope_id];
        let total = self.scopes.len();
        for sid in 0..total {
            let sid = crate::runtime::ScopeId(sid);
            if sid == scope_id {
                continue;
            }
            // is_descendant_of(sid, scope_id)?
            let mut cur = self.scopes.get(sid.0).and_then(|s| s.parent);
            let mut found = false;
            while let Some(p) = cur {
                if p == scope_id {
                    found = true;
                    break;
                }
                cur = self.scopes.get(p.0).and_then(|s| s.parent);
            }
            if found {
                to_visit.push(sid);
            }
        }
        // Walk: mark each scope cancelled, then cancel each task.
        let mut applied = 0usize;
        for sid in to_visit {
            if let Some(scope) = self.scopes.get_mut(sid.0) {
                scope.cancelled = true;
            }
            let handles = self
                .scopes
                .get(sid.0)
                .map(|s| s.tasks.clone())
                .unwrap_or_default();
            for h in handles {
                if self.request_task_cancel_with_reason(h, reason.clone()) {
                    applied += 1;
                }
            }
        }
        applied
    }

    // ────────────────────────────────────────────────────────────
    // v0.9 Step 3 — Scheduler park / resume / cancel helpers for
    // algebraic-effect-driven task state transitions (ADR-0017
    // §3.1, ADR-0019 §4.4.1, plan §3.1 / §3.2 / §4.4.4).
    //
    // These helpers consolidate the bookkeeping needed to drive a
    // task from Running -> Suspended { tag, reason } -> back to
    // Running when the wait condition resolves. They are used by:
    //
    // - Step 4: builtin_channel_send / recv (park on WouldBlock,
    //   wake via channel pair).
    // - Step 8: TASK_CANCEL(task, reason) / TASK_CANCEL_PARENT
    //   (raise Cancelled effect, transition to Cancelled).
    // - ADR-0019 §4.4.3: CALL_METHOD —— `MethodCall` tag 保留但**本版
    //   不产生**(D-4)。协议状态机当前是**同步**校验:违规当场报
    //   `E0050` / `E0051`,不走效果处理器。
    //
    // The existing infrastructure (Channel::push_*_waiter /
    // pop_*_waiter, TaskState::Suspended, YieldReason) is unchanged;
    // these helpers are additive. Step 4 + Step 8 wire them into
    // the eval path.
    // ────────────────────────────────────────────────────────────

    /// [v0.9 Step 3] Park `task_id` on `channel`'s sender_waiters or
    /// receiver_waiters list, transition it to
    /// `TaskState::Suspended { tag: Tag::ChannelOp, reason: YieldReason::SendingOn|_ | ReceivingOn|_ }`
    /// (via [`TaskState::suspended`], plan §9.1 Step 10), and
    /// remove it from the run queue. The caller is expected to
    /// have just failed a synchronous channel op
    /// (channel::TryResult::WouldBlock) and is converting it to a
    /// real suspension.
    ///
    /// `value` is `Some(v)` for a SEND waiter (the value the task
    /// wants to push); `None` for a RECV waiter (the value is
    /// unknown until paired with a sender).
    ///
    /// Returns the [`ChannelWaiter`] that was recorded (useful for
    /// tests). Returns `None` if `task_id` is out of range or already
    /// terminal (Suspended/Done/Cancelled) — the caller is expected
    /// to log the no-op for diagnostic clarity.
    pub fn park_for_channel_op(
        &mut self,
        task_id: TaskId,
        channel: RcHandle,
        dir: Direction,
        value: Option<Value>,
    ) -> Option<ChannelWaiter> {
        let slot = channel.0;
        let waiter = ChannelWaiter {
            task_id,
            direction: dir,
            value: value.clone(),
        };
        // Stage 1: register the waiter on the channel's wait list.
        let registered = if let Some(ch) = self.channels.get_mut(slot) {
            match dir {
                Direction::Send => {
                    ch.push_sender_waiter(task_id, value.clone().unwrap_or(Value::Null))
                }
                Direction::Recv => ch.push_receiver_waiter(task_id),
            }
            true
        } else {
            false
        };
        if !registered {
            return None;
        }
        // Stage 2: transition task state and remove from run queue.
        let task = self.tasks.get_mut(task_id.0)?;
        let reason = match dir {
            Direction::Send => YieldReason::SendingOn(channel),
            Direction::Recv => YieldReason::ReceivingOn(channel),
        };
        // WasmFX-style `Suspended { tag, reason }`. `tag` is derived
        // from `reason` via [`TaskState::suspended`] to keep the pair
        // consistent.
        task.state = TaskState::suspended(reason);
        self.run_queue.retain(|id| *id != task_id);
        // [W-30 / F-3] 挂起点变了（这里是通道收 / 通道发）⇒ 推进只读快照。
        self.publish_inspect_snapshot();
        Some(waiter)
    }

    /// [v0.9 Step 3] Pair one waiter from `channel`'s wait list and
    /// return it (with its pending value, if any) so the caller can
    /// resume it. The caller is responsible for actually re-enqueuing
    /// the task and transitioning its state from Suspended to
    /// Pending/Running — the channel-side bookkeeping (wait list
    /// removal) is the only thing this helper does.
    ///
    /// `dir` selects which side to pop: `Send` returns the head of
    /// `sender_waiters`; `Recv` returns the head of `receiver_waiters`.
    ///
    /// Returns `None` if the channel slot is out of range or no
    /// waiter is parked on the requested side.
    pub fn pop_channel_op_waiter(
        &mut self,
        channel: RcHandle,
        dir: Direction,
    ) -> Option<ChannelWaiter> {
        let slot = channel.0;
        let task_id = self.channels.get_mut(slot)?.pop_waiter(dir)?;
        Some(ChannelWaiter {
            task_id,
            direction: dir,
            value: None, // value is None for popped receivers; senders
                         // stored their value inline, the caller's
                         // channel.rs::send path already dequeued it
                         // and now transfers it to the paired recv.
                         // For the symmetry-test use case we just
                         // surface the task_id and direction.
        })
    }

    /// [v0.9 Step 3] Wake a task that was parked on a channel op,
    /// transitioning it `Suspended(ChannelOp)` → `Pending` and
    /// re-enqueueing it for the scheduler loop. Idempotent on tasks
    /// already in `Pending` / `Running` / terminal states.
    ///
    /// This is the `pair` half of the ChannelWaiter pair logic: when
    /// one task completes an op that frees a slot for a parked peer,
    /// the peer wakes up here. The peer then re-runs its body,
    /// retries the channel op, and proceeds normally.
    ///
    /// Returns `true` if the task was actually transitioned out of
    /// `Suspended`; `false` if the task was unknown, terminal, or
    /// already Pending / Running (defensive — pair logic should not
    /// wake an already-running task).
    pub fn wake_channel_op_waiter(&mut self, task_id: TaskId) -> bool {
        let is_parked = matches!(
            self.tasks.get(task_id.0).map(|t| &t.state),
            Some(TaskState::Suspended {
                reason: YieldReason::ReceivingOn(_) | YieldReason::SendingOn(_),
                ..
            })
        );
        if !is_parked {
            return false;
        }
        if let Some(t) = self.tasks.get_mut(task_id.0) {
            t.state = TaskState::Pending;
            // ⚠ [2026-10-25 / 审计 N5] 通道等待的唤醒**也是**「挂起点的再次求值」
            //   ⇒ 同样置恢复提示（挂起点不是 socket ⇒ `RESUME_NON_SOCKET`）。
            t.resume_hint = Some(RESUME_NON_SOCKET);
        }
        self.enqueue(task_id);
        // [W-30 / F-3] 挂起点解除 ⇒ 推进只读快照。
        self.publish_inspect_snapshot();
        true
    }

    // ── [项目扩展 / G-02] socket 就绪等待 ───────────────────────────────
    //
    // 「可挂起的 I/O 等待」：原生成员发现「现在没有数据」时返回
    // `Signal::Yield(YieldReason::SocketReady(id))`；求值器把任务挂到
    // `socket_waiters[id]`，并在 socket 就绪时唤醒它。
    //
    // ⚠ 与通道等待的差别只在**唤醒方**：通道由对端任务唤醒，socket 由宿主
    //   I/O 线程经就绪队列唤醒（`wlwl_std::tcp::take_ready`）。

    /// 把任务挂到某个 socket 上（等 I/O 就绪），并从运行队列里摘掉它。
    ///
    /// ⚠ [2026-10-25 / 审计 N4] 一个 socket **可以**有多个等待者：两个任务读
    ///   同一条连接是合法的（谁先读到算谁的，另一个被唤醒后发现没货 ⇒ 再等）。
    ///   此前这里用的是 `HashMap<i64, TaskId>`（**一 socket 一个等待者**），
    ///   第二个任务挂上来会**静默顶掉**第一个 ⇒ 第一个任务永远等不到唤醒，
    ///   只能耗到自己的截止时间（而它的等待者登记已经被删 ⇒ 连超时都判不准）。
    pub fn park_for_socket(&mut self, task_id: TaskId, socket_id: i64) {
        if let Some(t) = self.tasks.get_mut(task_id.0) {
            t.state = TaskState::suspended(YieldReason::SocketReady(socket_id));
            // ⚠ [2026-10-25 / 审计 N2] 又挂一次 ⇒ 上一次的「恢复提示」作废
            //   （新的一次等待还没有被重放求值过）。
            t.resume_hint = None;
        }
        self.run_queue.retain(|id| *id != task_id);
        {
            // ⚠ [2026-10-28 / B-2] **同一 `task_id` 在同一个 socket 的名单里至多出现一次**。
            //
            //   为什么现在必须去重：唤醒改成「**只唤醒一个**」之后，被唤醒的那个任务
            //   若发现没货会**再挂一次** ⇒ 若名单里已经有它，它就会**出现两次** ⇒
            //   一次就绪事件会把它**唤醒两次**（第二次是空唤醒 ⇒ 落选者拿到 `NULL`）
            //   ⇒ 惊群从「唤醒全部」变成「同一个任务被唤醒两次」——一样坏。
            let waiters = self.socket_waiters.entry(socket_id).or_default();
            waiters.retain(|id| *id != task_id);
            waiters.push(task_id);
        }
        // ⚠ [2026-10-25 / 审计 N3] 就绪事件可能**先于**这次 park 到达
        //   （原生成员返回 Signal 与真正挂上之间有一个窗口）⇒ 那个事件当时
        //   没有等待者、被记进了 `pending_ready` ⇒ 这里**立刻**消费它，
        //   免得白等一个轮询周期（≤50 ms）。
        if self.pending_ready.remove(&socket_id) {
            self.wake_socket_waiter(socket_id);
        }
        // [W-30 / F-3] 挂起点 = socket 就绪 ⇒ 推进只读快照。
        self.publish_inspect_snapshot();
    }

    /// socket 就绪 ⇒ 唤醒挂在它上面的**一个**任务（**FIFO**：队首那个）。
    /// 返回是否真的唤醒了。
    ///
    /// ⚠ [2026-10-28 / 需求清单 B-2] **只唤醒一个**（此前是「唤醒**全部**」）。
    ///
    ///   为什么：同一个监听句柄上**可以**有多个 acceptor 在等（审计 N4：同一条
    ///   连接可以有多个读者）。但**一次就绪事件只够一个连接** ⇒ 唤醒全部 ⇒
    ///   落选者被唤醒却**没货** ⇒ `TCP_ACCEPT` 返回 `NULL`（与超时**同形**）
    ///   ⇒ 调用方拿 `NULL` 去 `TCP_RECV` ⇒ `E0030` ⇒ 任务死 ⇒ `SCOPE` 提前退出
    ///   ⇒ 监听句柄随进程消失 ⇒ 客户端 RST。**这就是惊群。**
    ///   ⇒ 现在只唤醒**队首** ⇒ 其余等待者**留在名单里**（继续等**下一次**就绪
    ///   事件）⇒ 落选者**不被唤醒** ⇒ 不拿到 `NULL` ⇒ 保持存活并能继续接受
    ///   后续连接。
    ///
    /// ⚠ **其余等待者必须留在表里**：整张名单被摘掉的话，他们**永远等不到**
    ///   下一次唤醒 ⇒ 变成「永久挂起」——那比惊群更糟。
    ///
    /// ⚠ [2026-10-25 / 审计 N3] 找不到等待者时**不丢**事件：记进
    ///   `pending_ready`，等真正的等待者挂上来时立刻消费。
    pub fn wake_socket_waiter(&mut self, socket_id: i64) -> bool {
        let Some(mut waiters) = self.socket_waiters.remove(&socket_id) else {
            self.pending_ready.insert(socket_id);
            return false;
        };
        // ⚠ [2026-10-28 / 需求清单 B-2] 只唤醒**队首**一个（FIFO ⇒ 等待顺序 =
        //   挂起顺序 ⇒ 公平）；其余等待者**留在名单里**继续等**下一次**就绪事件。
        let mut chosen: Option<TaskId> = None;
        let mut rest: Vec<TaskId> = Vec::with_capacity(waiters.len());
        for task_id in waiters.drain(..) {
            let still_parked = matches!(
                self.tasks.get(task_id.0).map(|t| &t.state),
                Some(TaskState::Suspended {
                    reason: YieldReason::SocketReady(_),
                    ..
                })
            );
            if !still_parked {
                // 陈旧登记（那个任务已经不挂在 socket 上了）⇒ 丢掉。
                continue;
            }
            if chosen.is_none() {
                // 被唤醒的那个**不留在名单里** ⇒ 它之后再挂一次也不会重复登记。
                chosen = Some(task_id);
            } else {
                rest.push(task_id);
            }
        }
        // ⚠ 名单里还有人 ⇒ **必须留在表里** ⇒ 否则他们永远等不到下一次唤醒
        //   ⇒ 变成「永久挂起」——那比惊群更糟。
        if !rest.is_empty() {
            self.socket_waiters.insert(socket_id, rest);
        }
        let Some(task_id) = chosen else {
            return false;
        };
        if let Some(t) = self.tasks.get_mut(task_id.0) {
            t.state = TaskState::Pending;
            // [v0.12.0 / Q1] **这次等待结束了** ⇒ 它的截止时间**一并清掉**
            // （那是「那一次等待」的预算，socket 已就绪 ⇒ 用不上了）。
            // ⚠ 不清 ⇒ 那个截止时间会**继续挂着** ⇒ 之后某个无关的等待会被它
            //   打断（症状与「莫名超时」无法区分）。
            t.deadline_ms = None;
            // ⚠ [2026-10-25 / 审计 N2] 这次恢复是「**挂起点的再次求值**」⇒
            //   记下挂起点是哪个 socket ⇒ 成员据此**不得再挂一次**
            //   （并发册 §17.0 第 2 条）。
            t.resume_hint = Some(socket_id);
        }
        self.enqueue(task_id);
        // [W-30 / F-3] 挂起点解除 ⇒ 推进只读快照。
        self.publish_inspect_snapshot();
        true
    }

    /// 把某个任务从某个 socket 的等待者名单里摘掉（**只摘它自己**）。
    ///
    /// ⚠ [2026-10-25 / 审计 N4] 一 socket 多等待者 ⇒ 取消/超时只能摘**自己**，
    ///   不能把同 socket 上的其他人一起摘掉（那会让别人永远等不到唤醒）。
    pub fn remove_socket_waiter(&mut self, socket_id: i64, task_id: TaskId) {
        let Some(mut waiters) = self.socket_waiters.remove(&socket_id) else {
            return;
        };
        waiters.retain(|id| *id != task_id);
        if !waiters.is_empty() {
            self.socket_waiters.insert(socket_id, waiters);
        }
    }

    /// 当前挂在 socket 上的**等待者总数**（调度循环据此决定「要不要等就绪」）。
    pub fn socket_waiter_count(&self) -> usize {
        self.socket_waiters.values().map(|v| v.len()).sum()
    }

    /// 这个 socket 上**当前有没有**等待者？
    ///
    /// ⚠ [2026-10-25 / 审计 N2] 解释器侧据此**只取走自己的**就绪事件 ——
    ///   别人的原样留着（就绪集合是进程级的 ⇒ 同一进程里跑两个求值器时，
    ///   一个求值器不能把另一个的事件吃掉）。
    pub fn has_socket_waiter(&self, socket_id: i64) -> bool {
        self.socket_waiters.contains_key(&socket_id)
    }

    // ── [项目扩展 / B-5] 异步出站操作等待 ───────────────────────────────
    //
    // 「可挂起的出站等待」：原生成员（`wlwl-std` 的 `HTTP_REQUEST_ASYNC` /
    // `PROCESS_RUN_ASYNC`）把请求放到**工作线程**上跑，然后返回
    // `Signal::Yield(YieldReason::AsyncReady(操作 id))`；求值器把任务挂到
    // `async_waiters[操作 id]`，并在工作线程完成（就绪集合推进）时唤醒它。
    //
    // ⚠ 与 socket 等待**同族**（都是「可挂起的等待」），差别只在**唤醒方**：
    //   socket 由宿主 I/O 线程唤醒；这一族由**标准库自己的工作线程**唤醒。

    /// [B-5] 把任务挂到某个**异步出站操作**上（等它完成），并从运行队列里摘掉它。
    ///
    /// ⚠ [2026-10-28 / B-2 同款] **同一 `task_id` 在同一个操作 id 的名单里至多
    ///   出现一次**。
    ///
    ///   为什么现在必须去重：被唤醒的那个任务若发现产物**还没到**（例如它是被
    ///   **别的**理由唤醒的）会**再挂一次** ⇒ 若名单里已经有它，它就会**出现
    ///   两次** ⇒ 一次就绪事件会把它**唤醒两次**（第二次是空唤醒）⇒ 惊群从
    ///   「唤醒全部」变成「同一个任务被唤醒两次」——一样坏。
    pub fn park_for_async(&mut self, task_id: TaskId, op_id: i64) {
        if let Some(t) = self.tasks.get_mut(task_id.0) {
            t.state = TaskState::suspended(YieldReason::AsyncReady(op_id));
            // ⚠ [2026-10-25 / 审计 N2] 又挂一次 ⇒ 上一次的「恢复提示」作废
            //   （新的一次等待还没有被重放求值过）。
            t.resume_hint = None;
        }
        self.run_queue.retain(|id| *id != task_id);
        {
            let waiters = self.async_waiters.entry(op_id).or_default();
            waiters.retain(|id| *id != task_id);
            waiters.push(task_id);
        }
        // ⚠ **不需要**「就绪先到」的补偿（socket 那边的 `pending_ready`）：
        //   异步操作的就绪集合是**电平**（level）——「这个操作**已经**完成」是
        //   持续成立的状态，直到它被消费 ⇒ 操作在 park **之前**完成时，它**仍然**
        //   在就绪集合里 ⇒ 求值器下一次泵它时照样能唤醒这个任务 ⇒ **不丢事件**。
        // [W-30 / F-3] 挂起点 = 异步操作就绪 ⇒ 推进只读快照。
        self.publish_inspect_snapshot();
    }

    /// [B-5] 异步出站操作完成 ⇒ 唤醒挂在它上面的**全部**任务。
    /// 返回是否真的唤醒了。
    ///
    /// ⚠ **唤醒全部**（与 socket 那条「只唤醒队首一个」**故意不同**）：
    ///   异步操作的产物是**存在槽里、谁都能取**的 ⇒ 唤醒全部**不会**出现
    ///   「落选者被唤醒却没货」那种形态（socket 的就绪是**一次一个**的）。
    pub fn wake_async_waiter(&mut self, op_id: i64) -> bool {
        let Some(mut waiters) = self.async_waiters.remove(&op_id) else {
            return false;
        };
        let mut woke = false;
        for task_id in waiters.drain(..) {
            let still_parked = matches!(
                self.tasks.get(task_id.0).map(|t| &t.state),
                Some(TaskState::Suspended {
                    reason: YieldReason::AsyncReady(_),
                    ..
                })
            );
            if !still_parked {
                // 陈旧登记（那个任务已经不挂在这个操作上了）⇒ 丢掉。
                continue;
            }
            if let Some(t) = self.tasks.get_mut(task_id.0) {
                t.state = TaskState::Pending;
                // 这次等待结束了 ⇒ 它的截止时间一并清掉（同 socket 那条）。
                t.deadline_ms = None;
                // ⚠ [2026-10-25 / 审计 N2] 这次恢复是「**挂起点的再次求值**」⇒
                //   记下挂起点是**哪个操作** ⇒ 成员据此**不得再挂一次**
                //   （并发册 §17.0 第 2 条）。
                t.resume_hint = Some(op_id);
            }
            self.enqueue(task_id);
            woke = true;
        }
        // [W-30 / F-3] 挂起点解除 ⇒ 推进只读快照。
        self.publish_inspect_snapshot();
        woke
    }

    /// [B-5] 把某个任务从某个异步操作的等待者名单里摘掉（**只摘它自己**）。
    ///
    /// ⚠ 与 [`Scheduler::remove_socket_waiter`] 同款：同操作上可能还有别的
    ///   等待者（它们还得被唤醒）⇒ 不能把整张名单一起摘掉。
    pub fn remove_async_waiter(&mut self, op_id: i64, task_id: TaskId) {
        let Some(mut waiters) = self.async_waiters.remove(&op_id) else {
            return;
        };
        waiters.retain(|id| *id != task_id);
        if !waiters.is_empty() {
            self.async_waiters.insert(op_id, waiters);
        }
    }

    /// [B-5] 当前挂在异步出站操作上的**等待者总数**（调度循环据此决定
    /// 「要不要等就绪」）。
    pub fn async_waiter_count(&self) -> usize {
        self.async_waiters.values().map(|v| v.len()).sum()
    }

    /// [B-5] 这个异步操作上**当前有没有**等待者？
    ///
    /// ⚠ 解释器侧据此**只取走自己的**就绪事件 —— 别人的原样留着（就绪集合是
    ///   进程级的 ⇒ 同一进程里跑两个求值器时，一个求值器不能把另一个的
    ///   事件吃掉）。
    pub fn has_async_waiter(&self, op_id: i64) -> bool {
        self.async_waiters.contains_key(&op_id)
    }

    /// [B-5] 这个任务是不是正挂在某个**异步出站操作**上（等它完成）。
    pub fn task_parked_on_async(&self, task_id: TaskId) -> bool {
        matches!(
            self.tasks.get(task_id.0).map(|t| &t.state),
            Some(TaskState::Suspended {
                reason: YieldReason::AsyncReady(_),
                ..
            })
        )
    }

    /// [2026-10-25 / 审计 N2] 本任务当前这次恢复是不是「挂起点的再次求值」，
    /// 以及挂起点是哪个 socket。
    pub fn resume_hint(&self, task_id: TaskId) -> Option<i64> {
        self.tasks.get(task_id.0).and_then(|t| t.resume_hint)
    }

    /// [2026-10-25 / 审计 N2] 清掉本任务的恢复提示（挂起点的成员完成时调用）。
    pub fn clear_resume_hint(&mut self, task_id: TaskId) {
        if let Some(t) = self.tasks.get_mut(task_id.0) {
            t.resume_hint = None;
        }
    }

    // ── [G-08] 定时睡眠（挂起到某个绝对时刻）──────────────────────────
    //
    // 与 `deadline_ms`（G-13 的「最多等多久」）是**两件事**：
    //   * deadline 到点 ⇒ 等待**失败** ⇒ 置 `timed_out`；
    //   * 睡眠到点 ⇒ 等待**正常结束** ⇒ 任务继续跑。
    //
    // ⇒ 两套字段、两套唤醒，**不混**。

    /// 把任务挂起到绝对时刻 `at_ms`（单调钟毫秒）。
    ///
    /// 任务状态转 `Suspended(SleepUntil)` 并从运行队列摘掉；到点后由
    /// [`Scheduler::wake_due_sleepers`] 唤醒。
    pub fn park_for_timer(&mut self, task_id: TaskId, at_ms: i64) {
        if let Some(t) = self.tasks.get_mut(task_id.0) {
            t.state = TaskState::suspended(YieldReason::SleepUntil(at_ms));
            t.sleep_until_ms = Some(at_ms);
        }
        self.run_queue.retain(|id| *id != task_id);
        // [W-30 / F-3] 挂起点 = 睡到几点 ⇒ 推进只读快照。
        self.publish_inspect_snapshot();
    }

    /// 把**到期**的睡眠任务唤醒（转 `Pending` + 入队）。返回被唤醒的任务 id。
    ///
    /// ⚠ 与 [`Scheduler::expire_deadlines`] 分开：那里的到期是「**超时**」
    ///   （等待失败 ⇒ 置 `timed_out`）；这里到期是「**睡够了**」（正常结束）。
    pub fn wake_due_sleepers(&mut self, now_ms: i64) -> Vec<TaskId> {
        let mut woken = Vec::new();
        for idx in 0..self.tasks.len() {
            let Some(at) = self.tasks[idx].sleep_until_ms else {
                continue;
            };
            if at > now_ms {
                continue;
            }
            // 只有**仍挂着**的任务才该被唤醒（已被别的理由唤醒的 ⇒ 它已经跑过了）。
            let still_parked = matches!(
                self.tasks[idx].state,
                TaskState::Suspended {
                    reason: YieldReason::SleepUntil(_),
                    ..
                }
            );
            if !still_parked {
                self.tasks[idx].sleep_until_ms = None;
                continue;
            }
            // ⚠ 清定时器，但**置**「睡够了」标志 —— 后者由**睡眠成员**消费
            //   （它要认出「我是被唤醒后重跑的」⇒ 否则会再睡一次 ⇒ 无限循环）。
            //
            // ⚠ [v0.12.0 / Q8] 标的是**那一条**（按调用点记的那次睡眠）——
            //   别的调用点来问时**领不走**它（领错 ⇒ 那个调用点就不睡了）。
            // ⚠ 内层用 `run_idx`（**不**叫 `idx`）—— 否则它会**遮蔽**外层的任务下标。
            if let Some(run_idx) = self.tasks[idx].pending_sleep_run {
                if let Some(run) = self.tasks[idx].sleep_runs.get_mut(run_idx) {
                    run.elapsed = true;
                }
                self.tasks[idx].pending_sleep_run = None;
            }
            self.tasks[idx].sleep_until_ms = None;
            self.tasks[idx].state = TaskState::Pending;
            // ⚠ [2026-10-25 / 审计 N5] 定时器唤醒**也是**「挂起点的再次求值」
            //   ⇒ 同样要置恢复提示（挂起点**不是** socket ⇒ 用 `RESUME_NON_SOCKET`）
            //   ⇒ 否则同段里更早的 `TCP_ACCEPT` 会在重放时弹出空队列 ⇒ `NULL` ⇒ `E0030`。
            self.tasks[idx].resume_hint = Some(RESUME_NON_SOCKET);
            let id = self.tasks[idx].id;
            self.enqueue(id);
            woken.push(id);
        }
        woken
    }

    /// 所有睡眠任务里**最早**的那个到点时刻（调度循环据此决定「要等多久」）。
    pub fn earliest_sleep_deadline(&self) -> Option<i64> {
        self.tasks.iter().filter_map(|t| t.sleep_until_ms).min()
    }
    /// 某个任务是否正挂在 socket 上（等 I/O 就绪）。
    pub fn task_parked_on_socket(&self, task_id: TaskId) -> bool {
        matches!(
            self.tasks.get(task_id.0).map(|t| &t.state),
            Some(TaskState::Suspended {
                reason: YieldReason::SocketReady(_),
                ..
            })
        )
    }

    // ── [G-13] 截止时间（deadline）────────────────────────────────────
    //
    // 「最多等多久」这件事**必须**住在**调度器**里：等待是**可挂起**的
    // （任务被摘出运行队列），而「到点没有等到」这件事只有调度器能观察到
    // ——它是唯一一个既知道「谁挂着」又能让它「重新变成可运行」的地方。
    //
    // ⚠ 口径：**绝对**截止时间（真实单调钟毫秒）⇒ 语义是「这个任务最多还能
    //   活多久」，不是「每次等待各 ms」。这正是服务端要的：连接最多处理 5 秒 /
    //   优雅关闭的最后期限。
    //
    // ⚠ 计时用**真实单调钟**（`wlwl_value::real_mono_ms`），**不是**虚拟钟气泡
    //   里的那个钟 —— 气泡的虚拟钟只在 `SLEEP` 时前进，拿它计时 ⇒ 「气泡内的
    //   截止时间永远不到」。

    /// 给任务设**绝对**截止时间（真实单调钟毫秒）。返回是否设上了。
    pub fn set_task_deadline(&mut self, task_id: TaskId, abs_ms: i64) -> bool {
        let Some(t) = self.tasks.get_mut(task_id.0) else {
            return false;
        };
        t.deadline_ms = Some(abs_ms);
        true
    }

    /// 读任务的截止时间。
    pub fn task_deadline(&self, task_id: TaskId) -> Option<i64> {
        self.tasks.get(task_id.0).and_then(|t| t.deadline_ms)
    }

    /// 清掉任务的截止时间（「恢复成没有截止时间」）。
    pub fn clear_task_deadline(&mut self, task_id: TaskId) {
        if let Some(t) = self.tasks.get_mut(task_id.0) {
            t.deadline_ms = None;
        }
    }

    /// 读并**清掉**「已超时」标志。
    ///
    /// 谁读它：**等待操作**（`CHANNEL_RECV` / `CHANNEL_SEND`）在**重跑**时先读它
    /// ⇒ 命中就返回**超时值**，而不是再挂一次（否则会挂成**永远**）。
    pub fn take_timed_out(&mut self, task_id: TaskId) -> bool {
        let Some(t) = self.tasks.get_mut(task_id.0) else {
            return false;
        };
        std::mem::take(&mut t.timed_out)
    }

    /// 所有任务里**最早**的截止时间（调度循环据此决定「要等多久」）。
    ///
    /// ⚠ 只算**真正在等**的任务 —— 且只算**会被截止时间打断**的那三类等待
    ///   （通道收 / 通道发 / socket 读）。理由：
    ///   ① 一个**已经跑完**的任务身上不该还挂着截止时间（否则调度循环会为它
    ///      白等到点，白白拖慢别人）；
    ///   ② `AWAIT` 等子任务那种等待**不**认这个截止时间（超时后重跑会重新
    ///      `AWAIT`，语义上不是「这次等待超时了」）⇒ 不该被它打断。
    pub fn earliest_deadline(&self) -> Option<i64> {
        self.tasks
            .iter()
            .filter(|t| matches!(t.state, TaskState::Suspended { .. }))
            .filter_map(|t| match t.state {
                TaskState::Suspended {
                    reason:
                        YieldReason::ReceivingOn(_)
                        | YieldReason::SendingOn(_)
                        | YieldReason::SocketReady(_),
                    ..
                } => t.deadline_ms,
                _ => None,
            })
            .min()
    }

    /// 把**已到期**的任务唤醒，并置上「已超时」标志。返回被唤醒的任务 id。
    ///
    /// ⚠ 只有**仍挂着**（`Suspended`）的任务会超时 —— 已被对端唤醒的任务
    ///   早就拿到值了，不能再被超时抢走。
    ///
    /// ⚠ 只打断**会被截止时间打断**的那三类等待（通道收 / 通道发 / socket 读）
    ///   —— 见 [`Scheduler::earliest_deadline`] 的理由。
    ///
    /// ⚠ 唤醒前**必须把它从等待者名单里摘掉**（通道 / socket）——
    ///   否则对端来配对时会**再唤醒一次**（幽灵唤醒：一次超时等值两次）。
    pub fn expire_deadlines(&mut self, now_ms: i64) -> Vec<TaskId> {
        let mut fired = Vec::new();
        for idx in 0..self.tasks.len() {
            let Some(dl) = self.tasks[idx].deadline_ms else {
                continue;
            };
            if dl > now_ms {
                continue;
            }
            // 已经被对端唤醒（不是 Suspended）⇒ 它已经拿到值了 ⇒ 只清截止时间。
            let reason = match &self.tasks[idx].state {
                TaskState::Suspended { reason, .. } => Some(*reason),
                _ => None,
            };
            let Some(reason) = reason else {
                self.tasks[idx].deadline_ms = None;
                continue;
            };
            // 只打断「会被截止时间打断」的那三类等待。
            let (dir, ch) = match reason {
                YieldReason::ReceivingOn(ch) => (Direction::Recv, Some(ch)),
                YieldReason::SendingOn(ch) => (Direction::Send, Some(ch)),
                YieldReason::SocketReady(sid) => {
                    // ⚠ [2026-10-25 / 审计 N4] 只摘**这个**任务的登记 ——
                    //   同 socket 上可能还有别的等待者（它们还得被唤醒）。
                    self.remove_socket_waiter(sid, self.tasks[idx].id);
                    (Direction::Recv, None)
                }
                YieldReason::AsyncReady(op_id) => {
                    // ⚠ [B-5] 只摘**这个**任务的登记（同 socket 那条）。
                    self.remove_async_waiter(op_id, self.tasks[idx].id);
                    (Direction::Recv, None)
                }
                _ => continue,
            };
            // 摘掉等待者（通道 / socket）—— 否则会有幽灵唤醒。
            if let Some(ch) = ch {
                if let Some(c) = self.channels.get_mut(ch.0) {
                    c.remove_waiter(self.tasks[idx].id, dir);
                }
            }
            self.tasks[idx].timed_out = true;
            self.tasks[idx].deadline_ms = None;
            self.tasks[idx].state = TaskState::Pending;
            // ⚠ [2026-10-25 / 审计 N5] **超时唤醒也是「挂起点的再次求值」**
            //   ⇒ 必须置恢复提示，否则重放时 `TCP_ACCEPT` 不会去查它的备忘
            //   ⇒ 弹出空队列 ⇒ 返回 NULL ⇒ `TCP_RECV(NULL)` ⇒ `E0030`
            //   （实测：客户端晚于读截止发数据 ⇒ 任务直接死掉、连接句柄丢失、
            //     客户端收到 reset —— 而规范要求的超时形态
            //     `{bytes: [], text: "", eof: FALSE}` 在该形态下**不可达**）。
            // ⇒ 挂起点是**哪个 socket / 哪个异步操作**，就填哪个。
            match reason {
                YieldReason::SocketReady(sid) => self.tasks[idx].resume_hint = Some(sid),
                // ⚠ [B-5] 异步出站等待：挂起点是**那个操作 id**。
                YieldReason::AsyncReady(op_id) => self.tasks[idx].resume_hint = Some(op_id),
                _ => self.tasks[idx].resume_hint = Some(RESUME_NON_SOCKET),
            }
            let id = self.tasks[idx].id;
            self.enqueue(id);
            fired.push(id);
        }
        fired
    }

    // ── [G-24] 「有没有人管这个任务」──────────────────────────────────
    //
    // 一个任务失败时，失败只存在它自己的 `TaskResult::Failed` 里 ⇒
    // **只有 `AWAIT` 它的人才会看到**；没人 `AWAIT` ⇒ 失败**完全静默**
    // （没有诊断、没有 stderr、没有退出码）。对「每连接一个任务」的服务器来说，
    // 这意味着**一个 handler 崩了，服务器照常运行、只是不响应那个连接**。

    /// 有没有任务正停在 `AwaitingChild(this)` 上（有人在等它）。
    pub fn has_dependents(&self, task_id: TaskId) -> bool {
        self.tasks.iter().any(|t| {
            matches!(
                &t.state,
                TaskState::Suspended {
                    reason: YieldReason::AwaitingChild(c),
                    ..
                } if c.0 == task_id.0
            )
        })
    }

    /// 这个任务是不是正被某个 `AWAIT` 驱动着（`run_until_done` 的目标）。
    pub fn is_being_awaited(&self, task_id: TaskId) -> bool {
        self.awaiting_targets.contains(&task_id)
    }

    /// [v0.9 Step 3] Cancel a task that is parked on a channel op
    /// (or any other Suspended state). Transitions
    /// `Suspended(*) → Cancelled` and returns `true`. Wakes any
    /// dependents (AWAIT waiters) so they observe the cancellation
    /// at their next checkpoint.
    ///
    /// Distinct from `request_task_cancel` (advisory flag only) —
    /// this helper actually transitions the state. Used by:
    ///
    /// - Step 4 channel close: parked receiver waiters wake with
    ///   `Cancelled` (per plan §3.2 "关闭协议不变").
    /// - Step 8 TASK_CANCEL: completed cancellation transitions
    ///   Suspended → Cancelled (the advisory flag was set in E-B;
    ///   this is the F5+ completion step).
    /// - scope-exit force-cancel (D-D leak detector).
    pub fn cancel_suspended_task(&mut self, task_id: TaskId) -> bool {
        // [v0.12.0 / H.4.3] 先取出**宿主等待登记**(socket id / 睡眠时刻)与
        // **通道等待登记**(通道 id + 方向),再改状态 —— `self.tasks` 与
        // `self.socket_waiters` / `self.channels` 不能同时可变借用。
        //
        // [SR-039] 通道停泊**也**是 H.4.3 写明的清理范围(「若 τ 停泊在通道
        // `ch` 上,清空它的等待登记」)⇒ 与 socket / async / 定时器**同款**。
        let (socket_wait, timer_wait, async_wait, channel_wait) = match self.tasks.get(task_id.0) {
            Some(t) => match &t.state {
                TaskState::Suspended {
                    reason: YieldReason::SocketReady(sid),
                    ..
                } => (Some(*sid), None, None, None),
                TaskState::Suspended {
                    reason: YieldReason::SleepUntil(at),
                    ..
                } => (None, Some(*at), None, None),
                TaskState::Suspended {
                    reason: YieldReason::AsyncReady(op_id),
                    ..
                } => (None, None, Some(*op_id), None),
                TaskState::Suspended {
                    reason: YieldReason::ReceivingOn(ch),
                    ..
                } => (None, None, None, Some((*ch, Direction::Recv))),
                TaskState::Suspended {
                    reason: YieldReason::SendingOn(ch),
                    ..
                } => (None, None, None, Some((*ch, Direction::Send))),
                TaskState::Suspended { .. } => (None, None, None, None),
                _ => return false,
            },
            None => return false,
        };
        // ⚠ 并发册附录 H.4.3:取消 ⇒ **清空宿主等待登记**。
        //   不清 ⇒ 被取消的 socket 等待者仍留在 `socket_waiters` 里 ⇒
        //   `socket_waiter_count() > 0` ⇒ 调度循环会**空等**就绪事件
        //   （那个任务永远不会来唤醒它）；睡眠者也会一直占着 `sleep_until_ms`。
        if let Some(sid) = socket_wait {
            // ⚠ [2026-10-25 / 审计 N4] 只摘**这个**任务（同 socket 上别人还在等）。
            self.remove_socket_waiter(sid, task_id);
        }
        // ⚠ [B-5] 异步出站等待的登记**也**要清（同 socket 那条的理由）：
        //   不清 ⇒ 被取消的任务仍留在 `async_waiters` 里 ⇒
        //   `async_waiter_count() > 0` ⇒ 调度循环会**空等**就绪事件
        //   （那个任务永远不会来唤醒它）。
        if let Some(op_id) = async_wait {
            self.remove_async_waiter(op_id, task_id);
        }
        // [SR-039] 通道停泊 ⇒ **清空它的等待登记**（H.4.3 逐字：「若 τ 停泊在
        //   通道 `ch` 上,清空它的等待登记」）。
        //
        // ⚠ 不清的两个坏形态：
        //   ① **可与已取消的任务配对** —— 通道的等待方名单里还留着这个已经
        //      `Cancelled` 的任务 ⇒ 对端来配对时会把值交给一个**死任务**
        //      （幽灵交接）⇒ 那个值**无人接收**。
        //   ② **同步通道的 buf 残留值** —— 停泊的**发送方**把要发的值存在
        //      通道的 `sender_waiter_values` 里（同步通道容量为 0 ⇒ 值没有
        //      别处可放）⇒ 发送方被取消而登记不清 ⇒ 那个值**留在通道里**,
        //      后来者会收到一个「本不该存在」的值。
        //
        // ⚠ `remove_waiter` 收**方向**:收侧摘 `receiver_waiters`,
        //   发侧摘 `sender_waiters` **并同步摘** `sender_waiter_values`
        //   （两者是平行数组,见 `channel.rs`）。
        if let Some((ch, dir)) = channel_wait {
            if let Some(c) = self.channels.get_mut(ch.0) {
                c.remove_waiter(task_id, dir);
            }
        }
        if let Some(t) = self.tasks.get_mut(task_id.0) {
            t.state = TaskState::Cancelled;
            // 截止时间一并清掉:被取消的任务不该再被「到点」逻辑碰到。
            t.deadline_ms = None;
            t.timed_out = false;
            if timer_wait.is_some() {
                t.sleep_until_ms = None;
            }
        }
        self.run_queue.retain(|id| *id != task_id);
        self.wake_dependents(task_id);
        // [W-30 / F-3] 挂起点 = 终态（取消）⇒ 推进只读快照。
        self.publish_inspect_snapshot();
        true
    }

    // ── [SR-015 / ③] 就绪泵的**出口**（作用域排空）──────────────────────
    //
    // 「就绪泵」（socket / async 的就绪等待）在**没有**就绪事件时**必须**继续
    // 等 —— 那是「等 I/O 就绪」的语义（服务端的 accept 循环就在等下一个连接），
    // **不是**死锁。
    //
    // ⚠ 但**作用域退出**时那条等待是**收尾**的一部分：子任务「寿命**不超过**
    //   词法 `SCOPE`」（§17.1）⇒ 排空**必须有出口** ⇒ 否则一个「**无截止时间**」
    //   的 socket 等待会把整个程序**永久挂住**（实测：30 s 超时仍未退出，且
    //   异常展开途中已算出的诊断从未打印）。
    //
    // ⚠ 判据是**状态**，**不是**墙钟（仓内纪律：复杂度/行为判据不用墙钟比值）。

    /// [SR-015 / ③] 就绪泵的**停滞**判据 —— 「此刻**没有**可推进的事件」。
    ///
    /// 全部满足 ⇒ 停滞 ⇒ 调用方（就绪泵）**必须**停止等待并返回 ⇒ 让作用域
    /// 退出的 drain 继续走既有的**强制清理**路径（`force_cancel_scope_children`
    /// ⇒ X-24 的兜底半）⇒ 程序**能退出**。
    ///
    /// 1. **没有人**在等某个任务（`awaiting_targets` 空）—— 有人在等时停下
    ///    会把那个 `AWAIT` 变成**忙等**（泵不再阻塞）⇒ 不算停滞；
    /// 2. 运行队列**空**；
    /// 3. 没有**可运行**的任务（没有 `Pending` / `Running`）；
    /// 4. 调度器侧没有挂起就绪事件（`pending_ready`）；
    /// 5. 宿主就绪集合里**属于本调度器**的事件**一个都没有**（socket / async
    ///    两族）—— 别人的事件**不算**（就绪集合是进程级的）。
    ///
    /// ⚠ 判据 1 是「正常用途不破坏」的那道闸：服务端的 accept 循环是被
    ///   `AWAIT` **驱动**的 ⇒ 那一刻 `awaiting_targets` **非空** ⇒ 判据为假
    ///   ⇒ 泵**继续等**就绪事件（「socket 真正有连接到达时要能等到」）。
    ///
    /// ## 调用点（**在 `lib.rs` 那一侧** —— 本 crate 的 `lib.rs` 由并行改动独占）
    ///
    /// 作用域退出的排干循环（`Evaluator::scheduler_run_until_idle`）里，socket
    /// 与 async 两个分支**之前**判一次（两个分支都是 `continue` ⇒ 只在分支里
    /// 判会漏掉另一族）：
    ///
    /// ```text
    /// if (self.scheduler.socket_waiter_count() > 0
    ///     || self.scheduler.async_waiter_count() > 0)
    ///     && self.scheduler.readiness_pump_is_stalled()
    /// {
    ///     break;   // 无可推进的事件 ⇒ 交给作用域退出的强制清理
    /// }
    /// ```
    pub fn readiness_pump_is_stalled(&self) -> bool {
        if !self.awaiting_targets.is_empty() {
            return false;
        }
        if !self.run_queue.is_empty() {
            return false;
        }
        if self
            .tasks
            .iter()
            .any(|t| matches!(t.state, TaskState::Pending | TaskState::Running))
        {
            return false;
        }
        if !self.pending_ready.is_empty() {
            return false;
        }
        // 宿主就绪集合：**只认自己名下的**（与 `pump_socket_readiness` 同款口径
        // —— 别人的事件原样留着）。
        if wlwl_std::tcp::peek_ready()
            .iter()
            .any(|sid| self.has_socket_waiter(*sid))
        {
            return false;
        }
        if wlwl_std::net::async_op::peek_ready()
            .iter()
            .any(|op| self.has_async_waiter(*op))
        {
            return false;
        }
        true
    }

    /// [v0.9 Step 5 / ADR-0017 §3.4 / plan §3.4] Deadlock detection
    /// L1 strict. Scans one scope for tasks parked on a channel op
    /// (`Suspended(ReceivingOn | SendingOn)`); if two or more are
    /// parked AND no progress can be made (the scheduler has just
    /// drained the run queue with no wake), returns a cycle report.
    ///
    /// **Strict limits** (per plan §3.4):
    /// - **Same scope only** — cross-scope deadlocks are not
    ///   detected at L1.
    /// - **`YieldReason::Explicit` / `AwaitingChild` / `CancellationCheck`
    ///   are NOT deadlock candidates** — those are pure yields /
    ///   child waits; the task isn't blocked on an external event.
    /// - **Single parked task is NOT a deadlock** — that task is
    ///   just waiting for a peer that may arrive later.
    /// - **Cycle report** carries the parked task ids in FIFO
    ///   arrival order so consumers can display the wait chain.
    ///
    /// Returns `None` if no deadlock is found in `scope_id`.
    pub fn detect_deadlock_l1(&self, scope_id: ScopeId) -> Option<Vec<TaskId>> {
        let scope = self.scopes.get(scope_id.0)?;
        let parked: Vec<TaskId> = scope
            .tasks
            .iter()
            .filter_map(|h| {
                let task = self.tasks.get(h.id.0)?;
                if h.generation != task.generation {
                    return None;
                }
                if !matches!(
                    task.state,
                    TaskState::Suspended {
                        reason: YieldReason::ReceivingOn(_) | YieldReason::SendingOn(_),
                        ..
                    }
                ) {
                    return None;
                }
                Some(h.id)
            })
            .collect();
        if parked.len() < 2 {
            return None;
        }
        // [SR-015 修复 / 并发册 §17.7] 范围限制第 4 条：「同一通道上互为对端的
        // 挂起收发双方**不**构成死锁(见 §17.2.1 对端配对)」⇒ 先把那些
        // 「**能**配对推进」的互为对端摘掉 ⇒ 剩下的才是「没人可唤醒」的那批。
        let parked = self.exclude_mutual_channel_peers(&parked);
        if parked.len() < 2 {
            return None;
        }
        // Cycle report: list of parked task ids in the order they
        // appear in the scope's `tasks` list (which is the SPAWN
        // registration order). The full cycle analysis (sender ↔
        // receiver on the same channel) is Step 5's documented
        // extension; for v0.9 L1 we surface the wait-set shape.
        Some(parked)
    }

    /// [SR-015 修复 / 并发册 §17.7] 把「同一通道上**互为对端**」的挂起收发双方
    /// 从 L1 候选里摘掉。
    ///
    /// §17.7 范围限制第 4 条逐字：「同一通道上互为对端的挂起收发双方**不**构成
    /// 死锁(见 §17.2.1 对端配对)」。
    ///
    /// ⚠ **配对判定复用 `channel.rs` 的现成实现**（`try_pair_send` /
    ///   `try_pair_recv`）⇒ **不另写**一套「能不能配对」的等价判定。
    /// ⚠ 判定在**通道副本**上做 ⇒ **零副作用**（不真的配对、不动 `buf`、
    ///   不动等待名单）—— 死锁检测是**只读**的，**不得**改状态。
    fn exclude_mutual_channel_peers(&self, parked: &[TaskId]) -> Vec<TaskId> {
        // 候选里的停泊方按「通道 + 方向」分组。
        let mut senders: Vec<(usize, TaskId)> = Vec::new();
        let mut receivers: Vec<(usize, TaskId)> = Vec::new();
        for &id in parked {
            match self.tasks.get(id.0).map(|t| &t.state) {
                Some(TaskState::Suspended {
                    reason: YieldReason::SendingOn(ch),
                    ..
                }) => senders.push((ch.0, id)),
                Some(TaskState::Suspended {
                    reason: YieldReason::ReceivingOn(ch),
                    ..
                }) => receivers.push((ch.0, id)),
                _ => {}
            }
        }
        if senders.is_empty() || receivers.is_empty() {
            return parked.to_vec();
        }
        // 每条通道上：能配对推进 ⇒ `min(发送方数, 接收方数)` 对**不是**死锁。
        let mut paired: Vec<TaskId> = Vec::new();
        let mut slots: Vec<usize> = senders.iter().map(|(s, _)| *s).collect();
        slots.extend(receivers.iter().map(|(s, _)| *s));
        slots.sort_unstable();
        slots.dedup();
        for slot in slots {
            let n = senders
                .iter()
                .filter(|(s, _)| *s == slot)
                .count()
                .min(receivers.iter().filter(|(s, _)| *s == slot).count());
            if n == 0 {
                continue;
            }
            let Some(ch) = self.channels.get(slot) else {
                continue;
            };
            // ⚠ **配对能不能成功**由 `channel.rs` 的现成判定回答（不在这里另写）。
            if !channel_can_pair(ch) {
                continue;
            }
            // 按 FIFO 取前 n 个（与 `pop_sender_waiter` / `pop_receiver_waiter`
            // 同款口径：先到的先配对）。
            let mut taken = 0usize;
            for (s, id) in &senders {
                if *s == slot && taken < n {
                    paired.push(*id);
                    taken += 1;
                }
            }
            taken = 0;
            for (s, id) in &receivers {
                if *s == slot && taken < n {
                    paired.push(*id);
                    taken += 1;
                }
            }
        }
        parked
            .iter()
            .copied()
            .filter(|t| !paired.contains(t))
            .collect()
    }
}

/// [SR-015] 复用 `channel.rs` 的**现成配对判定**（`try_pair_send` /
///   `try_pair_recv`）回答「这条通道上的挂起收发双方**能**配对推进吗」。
///
/// ⚠ 判定在**通道副本**上做 ⇒ **零副作用**（不真的配对、不动 `buf`、
///   不动等待名单）—— 死锁检测是**只读**的，**不得**改状态。
fn channel_can_pair(ch: &crate::channel::Channel) -> bool {
    let mut probe = crate::channel::Channel::new(ch.id, ch.generation, ch.capacity);
    probe.closed = ch.closed;
    probe.sender_waiters = ch.sender_waiters.clone();
    probe.sender_waiter_values = ch.sender_waiter_values.clone();
    probe.receiver_waiters = ch.receiver_waiters.clone();
    // 发送侧：能把值**直接交给**某个停泊接收方（同步通道）⇒ 可配对。
    let send_side = probe.try_pair_send(Value::Null).is_some();
    // 接收侧：能**取走**某个停泊发送方的值 ⇒ 可配对。
    let recv_side = probe.try_pair_recv().is_some();
    send_side || recv_side
}

impl crate::channel::Channel {
    /// Pop one waiter from the channel's sender_waiters or
    /// receiver_waiters list, depending on `dir`. Convenience for
    /// the Scheduler helpers above; canonical implementation lives
    /// here so the existing [`crate::channel::Channel::pop_sender_waiter`]
    /// / [`crate::channel::Channel::pop_receiver_waiter`] stay
    /// unchanged (Step 4 / channel ops keep using those).
    fn pop_waiter(&mut self, dir: Direction) -> Option<crate::runtime::TaskId> {
        match dir {
            Direction::Send => self.pop_sender_waiter(),
            Direction::Recv => self.pop_receiver_waiter(),
        }
    }
}

/// Shared inner state across a scope subtree (future B5+).
///
/// B1 declares the alias so other modules can name it; the actual
/// shared state (e.g. cancellation token) is empty.
pub type ScopeShared = Rc<Scope>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Env;

    #[test]
    fn taskid_distinct() {
        assert_ne!(TaskId(0), TaskId(1));
    }

    #[test]
    fn handle_includes_generation() {
        let h1 = TaskHandle {
            id: TaskId(0),
            generation: 1,
        };
        let h2 = TaskHandle {
            id: TaskId(0),
            generation: 2,
        };
        assert_ne!(h1, h2, "generation must differentiate handle reuse");
    }

    #[test]
    fn next_task_id_plus_bump_produces_distinct_ids() {
        // The C2 helper triple is the production path (used by
        // builtin_spawn). next_task_id reads the NEXT FREE slot
        // index (i.e. self.tasks.len() at the moment of the call,
        // *not* a `tasks.len() + 1` advance). bump_generation
        // mints a fresh generation by reading then incrementing
        // self.next_generation. To exercise the *combined* effect
        // (a fresh slot id) we commit a real TaskEntry between
        // the two pairs, mirroring what builtin_spawn does. We
        // construct a minimal TaskEntry using a dummy closure
        // body; the test only cares about id / generation
        // inequality, not state.
        use crate::task::Task as TaskImpl;
        let mut s = Scheduler::new();
        // First allocation pair + commit
        let id_a = s.next_task_id();
        let gen_a = s.bump_generation();
        s.push_task(TaskImpl::new_pending(
            id_a,
            gen_a,
            Value::Null,
            crate::Env::new(),
            crate::runtime::ScopeId(0),
        ));
        // Second allocation pair + commit
        let id_b = s.next_task_id();
        let gen_b = s.bump_generation();
        assert_ne!(id_a, id_b, "after push_task the next slot id advances");
        assert_ne!(
            gen_a, gen_b,
            "second allocation must bump the generation counter"
        );
        assert_eq!(
            s.tasks.len(),
            1,
            "only one commit so far; id_b is the *next* slot"
        );
    }

    #[test]
    fn yield_reason_explicit_is_copy() {
        let r = YieldReason::Explicit;
        let _ = r; // unused warning silencer; just needs to be Copy
        fn is_copy<T: Copy>() {}
        is_copy::<YieldReason>();
    }

    #[test]
    fn cancel_scope_subtree_marks_all_descendants() {
        // [v0.7 Phase F-A / plan §3 F3] Direct Rust-level test of
        // the helper that `TASK_CANCEL_PARENT` calls. We build a
        // scope tree by hand (no eval, no path-B sync concerns)
        // and verify that `cancel_scope_subtree(root)` marks
        // every descendant scope's `cancelled = true` and sets
        // `cancel_requested = true` on every direct child task
        // of those scopes.
        //
        // Tree shape:
        //   root (id 0)
        //     ├── mid_a (id 1)
        //     │     ├── task_a1
        //     │     └── leaf (id 2)
        //     │           └── task_leaf
        //     └── mid_b (id 3)
        //           └── task_b1
        use crate::runtime::{Scope, ScopeId, TaskId, TaskState};
        use crate::task::Task as TaskImpl;
        use crate::{Env, Value};

        let mut s = Scheduler::new();
        // Scheduler::new() already pushed the root scope at index
        // 0 (ScopeId(0), parent None). We extend the tree by pushing
        // mid_a -> leaf -> mid_b so the final layout is:
        //   scopes[0] = root (already there)
        //   scopes[1] = mid_a  (parent: ScopeId(0))
        //   scopes[2] = leaf   (parent: ScopeId(1))
        //   scopes[3] = mid_b  (parent: ScopeId(0))
        s.scopes.push(Scope::new(ScopeId(1), Some(ScopeId(0))));
        s.scopes.push(Scope::new(ScopeId(2), Some(ScopeId(1))));
        s.scopes.push(Scope::new(ScopeId(3), Some(ScopeId(0))));

        // Allocate task slots 0..=3.
        for tid in 0..4 {
            let gen = s.bump_generation();
            s.tasks.push(TaskImpl::new_pending(
                TaskId(tid),
                gen,
                Value::Null,
                Env::new(),
                ScopeId(0),
            ));
            s.tasks[tid].state = TaskState::Pending;
        }
        // Register each task with its parent scope.
        s.scopes[1].tasks.push(crate::runtime::TaskHandle {
            id: TaskId(0),
            generation: 0,
        });
        s.scopes[1].tasks.push(crate::runtime::TaskHandle {
            id: TaskId(1),
            generation: 1,
        });
        s.scopes[2].tasks.push(crate::runtime::TaskHandle {
            id: TaskId(2),
            generation: 2,
        });
        s.scopes[3].tasks.push(crate::runtime::TaskHandle {
            id: TaskId(3),
            generation: 3,
        });

        // Invoke the helper.
        let applied = s.cancel_scope_subtree(ScopeId(0));

        // Every scope's `cancelled` flag must be true.
        assert!(s.scopes[0].cancelled, "root scope must be cancelled");
        assert!(s.scopes[1].cancelled, "mid_a must be cancelled");
        assert!(s.scopes[2].cancelled, "leaf must be cancelled");
        assert!(s.scopes[3].cancelled, "mid_b must be cancelled");
        // Every task's cancel_requested must be true.
        for tid in 0..4 {
            assert!(
                s.tasks[tid].cancel_requested,
                "task {tid} must have cancel_requested"
            );
        }
        // All 4 tasks should have been applied.
        assert_eq!(applied, 4, "4 tasks should be flagged");
    }

    #[test]
    fn cancel_scope_subtree_does_not_propagate_to_ancestors() {
        // [v0.7 Phase F-A / plan §3 F3] Top-down only. Cancelling
        // mid_a should NOT mark root or mid_b; only mid_a and
        // its descendant leaf.
        use crate::runtime::{Scope, ScopeId, TaskId, TaskState};
        use crate::task::Task as TaskImpl;
        use crate::{Env, Value};

        let mut s = Scheduler::new();
        // Same layout as the first test: root (scopes[0], already
        // pushed by Scheduler::new), mid_a (1), leaf (2), mid_b (3).
        s.scopes.push(Scope::new(ScopeId(1), Some(ScopeId(0))));
        s.scopes.push(Scope::new(ScopeId(2), Some(ScopeId(1))));
        s.scopes.push(Scope::new(ScopeId(3), Some(ScopeId(0))));
        for tid in 0..4 {
            let gen = s.bump_generation();
            s.tasks.push(TaskImpl::new_pending(
                TaskId(tid),
                gen,
                Value::Null,
                Env::new(),
                ScopeId(0),
            ));
            s.tasks[tid].state = TaskState::Pending;
        }
        s.scopes[1].tasks.push(crate::runtime::TaskHandle {
            id: TaskId(0),
            generation: 0,
        });
        s.scopes[1].tasks.push(crate::runtime::TaskHandle {
            id: TaskId(1),
            generation: 1,
        });
        s.scopes[2].tasks.push(crate::runtime::TaskHandle {
            id: TaskId(2),
            generation: 2,
        });
        s.scopes[3].tasks.push(crate::runtime::TaskHandle {
            id: TaskId(3),
            generation: 3,
        });

        // Cancel only mid_a.
        let applied = s.cancel_scope_subtree(ScopeId(1));
        // mid_a (2 tasks) + leaf (1 task) = 3 tasks flagged.
        assert_eq!(applied, 3, "mid_a has 2 child tasks; leaf has 1 -> 3 total");
        // mid_a and leaf cancelled; root and mid_b NOT cancelled.
        assert!(!s.scopes[0].cancelled, "root must NOT be cancelled");
        assert!(s.scopes[1].cancelled, "mid_a must be cancelled");
        assert!(s.scopes[2].cancelled, "leaf must be cancelled");
        assert!(!s.scopes[3].cancelled, "mid_b must NOT be cancelled");
        // Tasks 0 and 1 (in mid_a) and 2 (in leaf) cancelled;
        // task 3 (in mid_b) NOT cancelled.
        assert!(s.tasks[0].cancel_requested);
        assert!(s.tasks[1].cancel_requested);
        assert!(s.tasks[2].cancel_requested);
        assert!(
            !s.tasks[3].cancel_requested,
            "mid_b task must NOT be cancelled"
        );
    }

    #[test]
    fn scheduler_default_matches_new() {
        let a = Scheduler::default();
        let b = Scheduler::new();
        assert_eq!(a.tasks.len(), b.tasks.len());
        assert_eq!(a.run_queue.len(), b.run_queue.len());
        assert_eq!(a.next_generation, b.next_generation);
        assert_eq!(a.scopes.len(), 1, "new() seeds a root scope");
        assert_eq!(a.current_scope, Some(ScopeId(0)));
    }

    #[test]
    fn step_result_variants_are_distinct() {
        // B5a-1: StepResult is currently unreachable from real code
        // paths (no yield points exist), but the variant shape must
        // be testable so B5b can match on it. Use Box<YieldReason>
        // / Box<StepResult> because Yield / Blocked don't carry
        // Value-equality.
        use std::mem::discriminant;
        let d = discriminant(&StepResult::Done(Value::Null));
        let y = discriminant(&StepResult::Yield(YieldReason::Explicit));
        let b = discriminant(&StepResult::Blocked);
        assert_ne!(d, y, "Done and Yield must be distinct variants");
        assert_ne!(d, b, "Done and Blocked must be distinct variants");
        assert_ne!(y, b, "Yield and Blocked must be distinct variants");
    }

    #[test]
    fn step_result_yield_carries_yield_reason() {
        // The scheduler dispatches on the YieldReason payload; a
        // round-trip through Debug + Clone must preserve it so
        // wait-list bookkeeping stays consistent. (At B5a-1 we
        // can't reach this through eval, but the type contract
        // matters.)
        let r = YieldReason::AwaitingChild(TaskId(7));
        let cloned = r;
        assert_eq!(r, cloned);
    }

    // ────────────────────────────────────────────────────────────
    // v0.9 Step 3 lock tests — Scheduler park / resume / cancel
    // helpers + WasmFX-style Effect tag dispatch (ADR-0017 §3.1,
    // ADR-0019 §4.4.1, plan §3.1 / §3.2 / §4.4.4).
    // ────────────────────────────────────────────────────────────

    /// Build a Scheduler with one channel slot (id 0, buf=0, gen=1)
    /// and one Pending task (id 0, gen=1) registered on the root
    /// scope. Returns the scheduler + the task id + the channel id.
    fn fresh_scheduler_with_channel() -> (Scheduler, TaskId, RcHandle) {
        use crate::channel::Channel;
        use crate::task::Task as TaskImpl;
        let mut s = Scheduler::new();
        s.channels
            .push(Channel::new(crate::channel::ChannelId(0), 1, 0));
        let id = s.next_task_id();
        let gen = s.bump_generation();
        s.push_task(TaskImpl::new_pending(
            id,
            gen,
            Value::Null,
            Env::new(),
            ScopeId(0),
        ));
        s.scopes[0].tasks.push(crate::runtime::TaskHandle {
            id,
            generation: gen,
        });
        (s, id, crate::channel::ChannelId(0))
    }

    // ────────────────────────────────────────────────────────────
    // [W-30 / F-3] 运行期检视（只读快照 + 检视槽）的锁测试。
    // ────────────────────────────────────────────────────────────

    /// [W-30 / F-3] 任务挂起 ⇒ 快照里必须看得出「**挂在哪个挂起点**」。
    ///
    /// ⚠ 这是 F-3 三个读数里**只有运行期才看得到**的那一个:程序跑完之后,
    ///   作用域退出会把没结束的任务**硬取消**(并发册 §17.1:子任务寿命不超过
    ///   词法 `SCOPE`)⇒「suspended」只能在**运行中**被看到 ⇒ 这条用例守着
    ///   **发布**这条路(检视槽 → 快照)。
    #[test]
    fn the_inspect_slot_reports_the_suspend_point() {
        let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let (mut s, task_id, ch_id) = fresh_scheduler_with_channel();
        s.inspect_slot = Some(std::sync::Arc::clone(&slot));
        s.enqueue(task_id);
        s.park_for_channel_op(task_id, ch_id, Direction::Send, Some(Value::Integer(7)))
            .expect("park succeeds");
        let snapshot = slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .expect("the slot was published");
        assert_eq!(snapshot.tasks.len(), 1);
        assert_eq!(snapshot.tasks[0].state, "suspended");
        let sp = snapshot.tasks[0]
            .suspend_point
            .as_ref()
            .expect("a suspended task must carry its suspend point");
        assert_eq!(sp.kind, "channel_send");
        assert_eq!(sp.detail.as_deref(), Some("channel=0"));
        // 「已运行时长」= 快照时刻 − 启动时刻(同一个单调钟域)⇒ 不会为负。
        assert!(snapshot.tasks[0].elapsed_ms >= 0);
        assert!(snapshot.now_ms >= snapshot.tasks[0].started_at_ms);
    }

    /// [W-30 / F-3] 任务树 = **作用域树** + 挂在每个作用域上的任务
    /// (仓里没有「谁 spawn 了谁」的记录 ⇒ 不另建一套父子表)。
    #[test]
    fn the_snapshot_reports_the_task_tree() {
        let (s, task_id, _ch) = fresh_scheduler_with_channel();
        let snapshot = s.task_snapshot();
        assert_eq!(snapshot.scopes.len(), 1);
        assert_eq!(snapshot.scopes[0].id, 0);
        assert_eq!(snapshot.scopes[0].parent, None);
        assert_eq!(snapshot.scopes[0].task_ids, vec![task_id.0]);
        assert_eq!(snapshot.tasks.len(), 1);
        assert_eq!(snapshot.tasks[0].id, task_id.0);
        assert_eq!(snapshot.tasks[0].parent_scope, 0);
        assert_eq!(snapshot.tasks[0].state, "pending");
        assert!(snapshot.tasks[0].suspend_point.is_none());
    }

    /// [W-30 / F-3] `started_at_ms` 由**唯一**的构造器(`Task::new_pending`)填
    /// ⇒ 漏填**写不出来** ⇒ 「已运行时长」永远有一个真起点。
    #[test]
    fn every_task_carries_a_start_time() {
        let (s, _task_id, _ch) = fresh_scheduler_with_channel();
        let snapshot = s.task_snapshot();
        assert!(
            snapshot.tasks[0].started_at_ms >= 0,
            "started_at_ms must be filled at construction time"
        );
    }

    /// [W-30 / F-3] 没装检视槽 ⇒ 发布是**空操作**(普通程序零开销)。
    #[test]
    fn publishing_without_a_slot_is_a_no_op() {
        let (mut s, task_id, ch_id) = fresh_scheduler_with_channel();
        // 不装槽 ⇒ 不 panic、不分配、也不改变任何状态。
        s.park_for_channel_op(task_id, ch_id, Direction::Send, Some(Value::Integer(7)))
            .expect("park succeeds");
        assert!(s.inspect_slot.is_none());
    }

    // ────────────────────────────────────────────────────────────
    // [X-02b / S4] 作用域退出的硬清理(白盒守卫)
    // ────────────────────────────────────────────────────────────

    /// [X-02b / S4] 作用域退出时,**已被请求取消**且**仍停泊**的子任务必须被
    /// **强制取消**(`Suspended` ⇒ `Cancelled`)⇒ 不会因为「取消被推迟」而
    /// 活过作用域(并发册 §17.1「子任务寿命不超过词法 `SCOPE`」)。
    ///
    /// ⚠ 这是**白盒**守卫:`SHIELD` 那一支(「仍在屏蔽块内」)在用户程序里
    /// **不可达**(`AWAIT` **不停泊**调用方 —— 它把调度器跑到底、拿不到值
    /// 就报 `E0053`;阻塞型通道 park 又会**展开**屏蔽帧)⇒ 只有「已被请求
    /// 取消 + 仍停泊」这一支能被观测 ⇒ 在这里直接构造调度器状态来钉它。
    #[test]
    fn force_cancel_scope_children_terminates_a_cancelled_parked_child() {
        let (mut s, id, ch) = fresh_scheduler_with_channel();
        // Park the child on the channel op, then request a cancel for it.
        s.tasks[id.0].state = TaskState::suspended(YieldReason::ReceivingOn(ch));
        let handle = s.tasks[id.0].handle();
        assert!(
            s.request_task_cancel_with_reason(handle, None),
            "the advisory cancel must be accepted"
        );
        assert!(
            s.tasks[id.0].cancel_requested,
            "the advisory flag must be set"
        );
        assert!(
            matches!(s.tasks[id.0].state, TaskState::Suspended { .. }),
            "precondition: the child is still parked"
        );
        // Scope exit hard-cleanup => the parked + cancelled child is terminated.
        let forced = s.force_cancel_scope_children(ScopeId(0));
        assert_eq!(
            forced, 1,
            "exactly one cancelled+parked child must be force-cancelled"
        );
        assert!(
            matches!(s.tasks[id.0].state, TaskState::Cancelled),
            "the hard cleanup must transition Suspended -> Cancelled"
        );
    }

    /// [X-24] 子任务**停泊**在通道上、既没被取消也不在屏蔽块内 ⇒ 硬清理
    /// **同样**终止它。
    ///
    /// ⚠ 本期望于 2026-10-24 **改过**(X-24 收敛)—— 此前范围刻意收窄
    /// (只清「屏蔽块内 / 已被请求取消」)⇒ 这里断言「不动它」;而
    /// §17.1「`SCOPE` 返回前**必须**等待其子任务结束」要求**所有**非终态
    /// 子任务收尾 ⇒ 旧期望**不再代表规范** ⇒ 改为断言被终止。
    #[test]
    fn force_cancel_scope_children_terminates_a_plain_parked_child() {
        let (mut s, id, ch) = fresh_scheduler_with_channel();
        s.tasks[id.0].state = TaskState::suspended(YieldReason::ReceivingOn(ch));
        let forced = s.force_cancel_scope_children(ScopeId(0));
        assert_eq!(
            forced, 1,
            "an uncancelled parked child must also be force-cancelled (X-24)"
        );
        assert!(
            matches!(s.tasks[id.0].state, TaskState::Cancelled),
            "the parked child must be terminated, not left suspended"
        );
    }

    #[test]
    fn effect_tag_dispatch_round_trips_for_each_variant() {
        // The three canonical ADR-0017 / ADR-0019 §4.4.1 tags plus
        // the two §16.4 reserved OOP tags.
        let yield_eff = Effect::Yield { explicit: true };
        let channel_eff = Effect::ChannelOp {
            dir: Direction::Send,
            channel: crate::channel::ChannelId(0),
            value: Some(Value::Integer(7)),
        };
        let cancel_eff = Effect::Cancelled;
        let method_eff = Effect::MethodCall {
            method: "get".into(),
        };
        let proto_eff = Effect::ProtocolViolation {
            method: "inc".into(),
        };
        assert_eq!(yield_eff.tag(), Tag::Yield);
        assert_eq!(channel_eff.tag(), Tag::ChannelOp);
        assert_eq!(cancel_eff.tag(), Tag::Cancelled);
        assert_eq!(method_eff.tag(), Tag::MethodCall);
        assert_eq!(proto_eff.tag(), Tag::ProtocolViolation);
        // Distinct discriminants.
        use std::mem::discriminant;
        assert_ne!(
            discriminant(&yield_eff.tag()),
            discriminant(&channel_eff.tag()),
        );
        assert_ne!(
            discriminant(&channel_eff.tag()),
            discriminant(&cancel_eff.tag()),
        );
        assert_ne!(
            discriminant(&method_eff.tag()),
            discriminant(&proto_eff.tag()),
        );
    }

    #[test]
    fn direction_variants_are_distinct() {
        assert_ne!(Direction::Send, Direction::Recv);
    }

    #[test]
    fn channel_waiter_struct_round_trips() {
        // The ChannelWaiter struct is the canonical pair logic
        // payload — test the field shape.
        let w = ChannelWaiter {
            task_id: TaskId(7),
            direction: Direction::Recv,
            value: None,
        };
        assert_eq!(w.task_id, TaskId(7));
        assert_eq!(w.direction, Direction::Recv);
        assert_eq!(w.value, None);
        // value round-trip
        let w_send = ChannelWaiter {
            task_id: TaskId(8),
            direction: Direction::Send,
            value: Some(Value::Integer(42)),
        };
        assert_eq!(w_send.value, Some(Value::Integer(42)));
    }

    #[test]
    fn park_for_channel_op_marks_suspended_and_records_waiter() {
        // Send park on a sync (buf=0) channel: task transitions
        // from Pending -> Suspended(SendingOn), and the task id
        // is pushed onto the channel's sender_waiters list.
        let (mut s, task_id, ch_id) = fresh_scheduler_with_channel();
        s.enqueue(task_id);
        // Pre-state: task is Pending, run_queue has 1 entry.
        assert_eq!(s.run_queue.len(), 1);

        let waiter = s
            .park_for_channel_op(task_id, ch_id, Direction::Send, Some(Value::Integer(7)))
            .expect("park succeeds");

        // Post-state: task is Suspended { tag: ChannelOp, reason: SendingOn(ch) },
        // run_queue empty, channel's sender_waiters contains the task id.
        assert!(matches!(
            s.tasks[0].state,
            TaskState::Suspended {
                reason: YieldReason::SendingOn(c),
                ..
            } if c == ch_id
        ));
        assert_eq!(s.run_queue.len(), 0, "parked task removed from run queue");
        assert_eq!(s.channels[0].sender_waiters, vec![task_id]);
        assert_eq!(waiter.task_id, task_id);
        assert_eq!(waiter.direction, Direction::Send);
    }

    #[test]
    fn park_for_channel_op_recv_uses_receivers_waiters() {
        let (mut s, task_id, ch_id) = fresh_scheduler_with_channel();
        s.enqueue(task_id);
        let _ = s
            .park_for_channel_op(task_id, ch_id, Direction::Recv, None)
            .expect("park succeeds");
        assert!(matches!(
            s.tasks[0].state,
            TaskState::Suspended {
                reason: YieldReason::ReceivingOn(c),
                ..
            } if c == ch_id
        ));
        assert_eq!(s.channels[0].receiver_waiters, vec![task_id]);
    }

    #[test]
    fn park_for_channel_op_returns_none_for_unknown_channel() {
        // Out-of-range channel id — the helper must refuse to park
        // a task on a non-existent slot rather than silently
        // swallowing.
        let (mut s, task_id, _ch_id) = fresh_scheduler_with_channel();
        s.enqueue(task_id);
        let bogus = crate::channel::ChannelId(999);
        let res = s.park_for_channel_op(task_id, bogus, Direction::Send, None);
        assert!(res.is_none(), "out-of-range channel must return None");
        // Task state is unchanged.
        assert!(matches!(s.tasks[0].state, TaskState::Pending));
    }

    #[test]
    fn wake_channel_op_waiter_pair_resumes_parked_task() {
        // Lock test plan §3.2: ChannelWaiter::pair resumes both
        // sides. We park a task as receiver, then "pair" by waking
        // it (the channel send that pairs with it is Step 4's job).
        let (mut s, task_id, ch_id) = fresh_scheduler_with_channel();
        s.enqueue(task_id);
        s.park_for_channel_op(task_id, ch_id, Direction::Recv, None)
            .expect("park");

        // Pre-wake: task is Suspended { reason: ReceivingOn(_) }, run_queue empty.
        assert!(matches!(
            s.tasks[0].state,
            TaskState::Suspended {
                reason: YieldReason::ReceivingOn(_),
                ..
            }
        ));
        assert_eq!(s.run_queue.len(), 0);

        // Wake: task transitions Suspended -> Pending, re-enqueued.
        let woke = s.wake_channel_op_waiter(task_id);
        assert!(woke, "wake must succeed for Suspended(ChannelOp) task");
        assert!(matches!(s.tasks[0].state, TaskState::Pending));
        assert_eq!(s.run_queue.len(), 1, "woken task must be re-enqueued");
        assert_eq!(s.run_queue.front(), Some(&task_id));
    }

    #[test]
    fn wake_channel_op_waiter_returns_false_for_running_or_done() {
        // Defensive: only Suspended(ChannelOp) tasks are valid
        // wake targets. A Running task, Done task, or non-channel-op
        // Suspended task must return false (the scheduler's pair path
        // would not target them in practice, but the helper
        // contract is explicit).
        let (mut s, task_id, _ch_id) = fresh_scheduler_with_channel();
        // Case 1: Pending task.
        s.enqueue(task_id);
        assert!(!s.wake_channel_op_waiter(task_id));
        // Case 2: Running task.
        s.tasks[0].state = TaskState::Running;
        assert!(!s.wake_channel_op_waiter(task_id));
        // Case 3: Suspended but not on a channel op.
        s.tasks[0].state = TaskState::suspended(YieldReason::Explicit);
        assert!(!s.wake_channel_op_waiter(task_id));
        // Case 4: terminal.
        s.tasks[0].state = TaskState::Done(Box::new(TaskResult::Ok(Value::Null)));
        assert!(!s.wake_channel_op_waiter(task_id));
    }

    #[test]
    fn pop_channel_op_waiter_removes_from_wait_list() {
        let (mut s, task_id, ch_id) = fresh_scheduler_with_channel();
        s.enqueue(task_id);
        s.park_for_channel_op(task_id, ch_id, Direction::Recv, None)
            .expect("park");
        assert_eq!(s.channels[0].receiver_waiters.len(), 1);

        // Pop wakes via the channel's own pop_receiver_waiter helper.
        let popped = s
            .pop_channel_op_waiter(ch_id, Direction::Recv)
            .expect("pop succeeds");
        assert_eq!(popped.task_id, task_id);
        assert_eq!(popped.direction, Direction::Recv);
        assert!(
            s.channels[0].receiver_waiters.is_empty(),
            "popped waiter must be removed from channel's wait list"
        );
        // The parked task's state is still Suspended at this point
        // — the caller's pair path must call wake_channel_op_waiter
        // separately to transition Suspended -> Pending and re-enqueue.
        assert!(matches!(
            s.tasks[0].state,
            TaskState::Suspended {
                reason: YieldReason::ReceivingOn(_),
                ..
            }
        ));
    }

    #[test]
    fn cancel_suspended_task_transitions_to_cancelled() {
        let (mut s, task_id, ch_id) = fresh_scheduler_with_channel();
        s.enqueue(task_id);
        s.park_for_channel_op(task_id, ch_id, Direction::Recv, None)
            .expect("park");
        // Pre: Suspended { reason: ReceivingOn(_) }, in wait list.
        assert!(matches!(
            s.tasks[0].state,
            TaskState::Suspended {
                reason: YieldReason::ReceivingOn(_),
                ..
            }
        ));
        assert_eq!(s.channels[0].receiver_waiters.len(), 1);

        let cancelled = s.cancel_suspended_task(task_id);
        assert!(cancelled);
        // Post: Cancelled (terminal), out of run queue, **通道等待登记已清**.
        assert!(matches!(s.tasks[0].state, TaskState::Cancelled));
        assert_eq!(s.run_queue.len(), 0);
        // [SR-039] 取消 ⇒ **清空通道等待登记**（并发册附录 H.4.3 逐字：
        // 「若 τ 停泊在通道 `ch` 上,清空它的等待登记」）。
        //
        // ⚠ **本用例原来钉的是相反的行为**（旧断言：
        //   `assert_eq!(s.channels[0].receiver_waiters, vec![task_id])`,
        //   注释写「cancel_suspended_task does NOT pop the channel waiter;
        //   that's the channel-close path's job」）。
        //   那条注释把**两件不同的事**混成了一件：
        //   * 「通道**关闭**时清空该通道上**所有**等待者」——那是
        //     `Channel::close` 的职责（它把两张名单整体换出）；
        //   * 「**单个任务**被取消时清空**它自己**的等待登记」——那是
        //     H.4.3 对取消的规定，原实现**独缺**这一支（socket / async /
        //     定时器三支都有）。
        //   ⇒ 旧断言钉住的是**缺陷**，不是契约：不清登记 ⇒
        //     ① 已取消的任务仍留在等待名单里 ⇒ 对端来配对时会把值交给一个
        //        **死任务**（幽灵交接）；
        //     ② 停泊的**发送方**被取消时，它要发的值仍留在通道的
        //        `sender_waiter_values` 里（同步通道 buf 残留值）⇒ 后来者
        //        会收到一个本不该存在的值。
        assert!(
            s.channels[0].receiver_waiters.is_empty(),
            "H.4.3: cancelling a task parked on a channel must clear its wait \
             registration — otherwise a later peer pairs with a dead task"
        );
    }

    #[test]
    fn cancel_suspended_task_returns_false_for_running_or_done() {
        let (mut s, task_id, _ch_id) = fresh_scheduler_with_channel();
        // Pending: not yet suspended.
        s.enqueue(task_id);
        assert!(!s.cancel_suspended_task(task_id));
        // Running.
        s.tasks[0].state = TaskState::Running;
        assert!(!s.cancel_suspended_task(task_id));
        // Already Cancelled.
        s.tasks[0].state = TaskState::Cancelled;
        assert!(!s.cancel_suspended_task(task_id));
    }

    #[test]
    fn suspend_resume_cancel_cycle_full_pair_logic() {
        // Integration-style lock test combining park / wake / cancel
        // to cover the full Scheduler pair-logic surface. Two tasks:
        // a sender parked on a full channel, a receiver parked on
        // the same channel. The "pair" path is: cancel the receiver
        // (simulating channel close), confirm sender stays parked
        // but receiver transitions to Cancelled.
        use crate::channel::Channel;
        use crate::task::Task as TaskImpl;

        let mut s = Scheduler::new();
        s.channels
            .push(Channel::new(crate::channel::ChannelId(0), 1, 0));
        // Two tasks.
        for tid in 0..2usize {
            let gen = s.bump_generation();
            s.push_task(TaskImpl::new_pending(
                TaskId(tid),
                gen,
                Value::Null,
                Env::new(),
                ScopeId(0),
            ));
            s.scopes[0].tasks.push(crate::runtime::TaskHandle {
                id: TaskId(tid),
                generation: gen,
            });
        }
        let sender_id = TaskId(0);
        let receiver_id = TaskId(1);
        let ch_id = crate::channel::ChannelId(0);
        s.enqueue(sender_id);
        s.enqueue(receiver_id);

        // Park both: sender on send, receiver on recv.
        s.park_for_channel_op(sender_id, ch_id, Direction::Send, Some(Value::Integer(7)))
            .expect("park sender");
        s.park_for_channel_op(receiver_id, ch_id, Direction::Recv, None)
            .expect("park receiver");

        // Both suspended, run_queue empty.
        assert!(matches!(
            s.tasks[0].state,
            TaskState::Suspended {
                reason: YieldReason::SendingOn(_),
                ..
            }
        ));
        assert!(matches!(
            s.tasks[1].state,
            TaskState::Suspended {
                reason: YieldReason::ReceivingOn(_),
                ..
            }
        ));
        assert_eq!(s.run_queue.len(), 0);

        // Simulate channel close: cancel the receiver (it will
        // observe Cancelled at its next checkpoint and return
        // ERR(kind="Cancelled") per plan §3.2 / §5.4).
        assert!(s.cancel_suspended_task(receiver_id));
        assert!(matches!(s.tasks[1].state, TaskState::Cancelled));

        // Sender is still parked — channel close does not wake
        // senders (per plan §5.3 "SEND-on-closed is E0054"). The
        // send path will raise E0054 when the sender wakes up via
        // scope-exit force-cancel or TASK_CANCEL.
        assert!(matches!(
            s.tasks[0].state,
            TaskState::Suspended {
                reason: YieldReason::SendingOn(_),
                ..
            }
        ));
    }

    // ────────────────────────────────────────────────────────────
    // [v0.9 Step 8 / plan §4.4.2 / ADR-0019 §4.4.2] Tag/payload
    // cancellation — runtime-level lock tests.
    //
    // These tests pin the wire-format contract introduced by Step 8
    // on the Scheduler API surface:
    //   * `Task::merge_cancel_reason` is **FIFO**: the first
    //     non-None reason wins; subsequent reasons are ignored.
    //     This matches plan §4.4.2 ("the reason the task happened to
    //     be cancelled", not a merge of all reasons).
    //   * `Scheduler::request_task_cancel_with_reason` records the
    //     reason on `Task::cancel_reason` so `builtin_await` can
    //     surface it as `payload.reason` on the AWAIT(h)
    //     `ERR(Cancelled)` dict.
    //   * `Scheduler::cancel_siblings_in_scope_with_reason` and
    //     `Scheduler::cancel_scope_subtree_with_reason` propagate
    //     the reason to every targeted task in the subtree (first
    //     non-None wins per task — independent FIFO clocks).

    #[test]
    fn task_merge_cancel_reason_first_non_none_wins_fifo() {
        use crate::task::Task as TaskImpl;
        let mut t = TaskImpl::new_pending(TaskId(0), 1, Value::Null, Env::new(), ScopeId(0));
        assert!(t.cancel_reason.is_none());

        // First non-None reason wins.
        let r1 = Value::dict(vec![(
            Value::String("from".into()),
            Value::String("first".into()),
        )]);
        t.merge_cancel_reason(Some(r1.clone()));
        assert_eq!(
            t.cancel_reason,
            Some(r1.clone()),
            "first non-None reason must stick"
        );

        // Second non-None reason is dropped (FIFO).
        let r2 = Value::dict(vec![(
            Value::String("from".into()),
            Value::String("second".into()),
        )]);
        t.merge_cancel_reason(Some(r2));
        assert_eq!(
            t.cancel_reason,
            Some(r1),
            "subsequent non-None reasons must be ignored"
        );

        // None after a stuck reason is also dropped.
        t.merge_cancel_reason(None);
        assert!(
            t.cancel_reason.is_some(),
            "None after a stuck reason must NOT clear the field"
        );
    }

    #[test]
    fn request_task_cancel_with_reason_records_dict_in_cancel_reason() {
        use crate::task::Task as TaskImpl;
        let mut s = Scheduler::new();
        // Allocate one task slot and put it in a scope so request
        // can address it by handle.
        let t = TaskImpl::new_pending(TaskId(0), 1, Value::Null, Env::new(), ScopeId(0));
        // State Pending is the entry condition for the
        // `needs_enqueue` branch in
        // `request_task_cancel_with_reason`.
        assert!(matches!(t.state, TaskState::Pending));
        s.push_task(t);
        // ScopeId(0) is auto-created by Scheduler::new(); we don't
        // need to register the task in any scope — the test only
        // exercises `request_task_cancel_with_reason` directly.
        let h = TaskHandle {
            id: TaskId(0),
            generation: 1,
        };
        let reason = Value::dict(vec![
            (
                Value::String("reason".into()),
                Value::String("shutdown".into()),
            ),
            (Value::String("code".into()), Value::Integer(42)),
        ]);
        assert!(s.request_task_cancel_with_reason(h, Some(reason.clone())));
        assert_eq!(
            s.tasks[0].cancel_reason,
            Some(reason),
            "cancel_reason must reflect the supplied dict"
        );
        assert!(s.tasks[0].cancel_requested, "cancel_requested must flip");
    }

    #[test]
    fn cancel_siblings_in_scope_with_reason_propagates() {
        use crate::task::Task as TaskImpl;
        let mut s = Scheduler::new();
        // One scope, three tasks (siblings). Each starts Pending so
        // cancel_requested + cancel_reason both stick.
        for i in 0..3 {
            let t = TaskImpl::new_pending(TaskId(i), 1, Value::Null, Env::new(), ScopeId(0));
            s.push_task(t);
            s.scopes[0].register_task(TaskHandle {
                id: TaskId(i),
                generation: 1,
            });
        }
        let reason = Value::dict(vec![(
            Value::String("graceful".into()),
            Value::Boolean(true),
        )]);
        let applied =
            s.cancel_siblings_in_scope_with_reason(ScopeId(0), None, Some(reason.clone()));
        assert_eq!(applied, 3, "all 3 siblings must be marked cancelled");
        for i in 0..3 {
            assert!(s.tasks[i].cancel_requested, "task {} must be cancelled", i);
            assert_eq!(
                s.tasks[i].cancel_reason,
                Some(reason.clone()),
                "task {} must carry the same reason",
                i
            );
        }
    }

    #[test]
    fn cancel_scope_subtree_with_reason_propagates_to_descendants() {
        use crate::task::Task as TaskImpl;
        let mut s = Scheduler::new();
        // `Scheduler::new()` pre-creates ScopeId(0) as the root
        // (parent = None). To exercise cross-scope propagation we
        // add a child scope ScopeId(1) with parent = Some(ScopeId(0))
        // — this is the typical SCOPE(...) shape from
        // `builtin_scope`'s scope-creation path.
        s.scopes.push(Scope::new(ScopeId(1), Some(ScopeId(0))));
        // Three tasks: two in the root (ScopeId(0)), one in the
        // descendant (ScopeId(1)). Each starts Pending so the
        // `needs_enqueue` branch in
        // `request_task_cancel_with_reason` fires.
        for (i, sid) in [ScopeId(0), ScopeId(0), ScopeId(1)].iter().enumerate() {
            let t = TaskImpl::new_pending(TaskId(i), 1, Value::Null, Env::new(), *sid);
            s.push_task(t);
            s.scopes[sid.0].register_task(TaskHandle {
                id: TaskId(i),
                generation: 1,
            });
        }
        let reason = Value::dict(vec![(
            Value::String("tag".into()),
            Value::String("preempt".into()),
        )]);
        let applied = s.cancel_scope_subtree_with_reason(ScopeId(0), Some(reason.clone()));
        assert_eq!(
            applied, 3,
            "all 3 tasks in root + descendant must be cancelled"
        );
        for i in 0..3 {
            assert!(s.tasks[i].cancel_requested, "task {} cancel flag", i);
            assert_eq!(
                s.tasks[i].cancel_reason,
                Some(reason.clone()),
                "task {} reason propagation across scope depth",
                i
            );
        }
    }
    // ── 决策 D-4(v0.10 范围澄清):保留 tag 面 + 明文「本版不产生」 ──
    //
    // 这两条一起钉住 B′ 的两头,任何一头单独漂移都不会被 CI 抓到:
    //   ①枚举里两个变体**仍在**(代数效果后端迁移的 tag 面就位);
    //   ②规范**明文声明**本版不产生(不许实现依赖它们产生可观察行为)。
    // 删变体、或把「不产生」这句从规范里删掉,都会让下面某条红。

    /// tag 面就位:`MethodCall` / `ProtocolViolation` 仍在 `Effect` 与
    /// `Tag` 里,且一一对应。删掉它们就要回头改 WasmFX 后端的 tag 面。
    #[test]
    fn the_reserved_oop_effect_tags_are_still_in_the_enum() {
        let m = Effect::MethodCall {
            method: "get".into(),
        };
        assert_eq!(m.tag(), Tag::MethodCall);
        let p = Effect::ProtocolViolation {
            method: "inc".into(),
        };
        assert_eq!(p.tag(), Tag::ProtocolViolation);
    }

    /// 规范必须**明文**写出「不由运行期产生」。这是 D-4 落到纸面的唯一凭据:
    /// 枚举里有 tag 是一半,规范承认它不被 raise 是另一半。
    #[test]
    fn the_spec_states_the_oop_effect_tags_are_not_raised() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("docs")
            .join("wlwl-spec-reference.md");
        let spec = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read the spec at {}: {}", path.display(), e));
        for tag in ["MethodCall", "ProtocolViolation"] {
            assert!(
                spec.contains(tag),
                "the spec must name the reserved tag {}",
                tag
            );
        }
        // 「不由运行期产生」这句必须在场,否则规范等于没裁决 D-4。
        assert!(
            spec.contains("不由运行期产生"),
            "the spec must state that the reserved OOP tags are not produced \
             by the runtime (decision D-4)"
        );
    }

    // ── [2026-10-25 / 审计 N3 + N4] socket 等待者表 ──────────────────────

    /// 造一个 `Pending` 任务放进调度器（测试用）。
    fn push_test_task(s: &mut Scheduler, tid: usize) -> TaskId {
        use crate::runtime::ScopeId;
        use crate::task::Task as TaskImpl;
        use crate::Env;
        use crate::Value;
        let gen = s.bump_generation();
        let id = TaskId(tid);
        s.tasks.push(TaskImpl::new_pending(
            id,
            gen,
            Value::Null,
            Env::new(),
            ScopeId(0),
        ));
        id
    }

    /// [N3] 就绪事件在「没有等待者」时**不能丢** —— 记进 `pending_ready`，
    /// 等真正的等待者挂上来时**立刻**唤醒它（否则就得再等一次推送 ——
    /// 对监听 socket 而言那意味着「等下一个连接」）。
    #[test]
    fn a_ready_event_that_arrives_before_the_waiter_is_not_lost() {
        let mut s = Scheduler::new();
        // 事件先到：那时**没有**等待者。
        assert!(
            !s.wake_socket_waiter(7),
            "waking a socket with no waiter must report that nobody woke"
        );
        assert!(
            s.pending_ready.contains(&7),
            "the ready event must be kept, not dropped"
        );
        // 等待者后到 ⇒ 应当**立刻**被唤醒（不必再等一个轮询周期）。
        let id = push_test_task(&mut s, 0);
        s.park_for_socket(id, 7);
        assert!(
            !matches!(s.tasks[0].state, TaskState::Suspended { .. }),
            "the waiter must not stay parked: the ready event was already there"
        );
        assert!(
            !s.pending_ready.contains(&7),
            "the pending ready event must be consumed"
        );
    }

    /// [N4 + B-2] 一个 socket **可以**有多个等待者（两个任务读同一条连接是合法的）
    /// ⇒ **都登记**；但一次就绪事件**只唤醒一个**（FIFO 队首）⇒ 其余**留在名单里**。
    ///
    /// ⚠ 此前这条用例钉的是「**全部**被唤醒」——那正是**惊群**本身：一次就绪
    ///   事件只够**一个**连接 ⇒ 唤醒全部 ⇒ 落选者被唤醒却没货 ⇒ `TCP_ACCEPT`
    ///   返回 `NULL`（与超时同形）⇒ 调用方拿 `NULL` 去 `TCP_RECV` ⇒ `E0030`
    ///   ⇒ 任务死。
    /// ⚠ **「可以挂多个」这条不变**（不许把名单砍成「只留一个」）⇒ 变的是
    ///   **唤醒几个**，不是**允许挂几个**。
    #[test]
    fn two_tasks_may_wait_on_the_same_socket_and_only_one_is_woken() {
        let mut s = Scheduler::new();
        let a = push_test_task(&mut s, 0);
        let b = push_test_task(&mut s, 1);
        s.park_for_socket(a, 9);
        s.park_for_socket(b, 9);
        assert_eq!(
            s.socket_waiter_count(),
            2,
            "both waiters must be registered — the second one must not displace the first"
        );
        assert!(
            s.wake_socket_waiter(9),
            "the socket is ready ⇒ somebody must wake"
        );
        // ⚠ **只唤醒队首那个**（FIFO ⇒ 先挂起的先醒）。
        assert!(
            matches!(s.tasks[0].state, TaskState::Pending),
            "the first waiter (FIFO head) must be woken by the ready event"
        );
        assert!(
            matches!(s.tasks[1].state, TaskState::Suspended { .. }),
            "the second waiter must **not** be woken — one ready event carries one \
             connection; waking it too would hand it a `NULL` (the thundering herd)"
        );
        // ⚠ **其余等待者必须留在名单里** ⇒ 否则它们永远等不到下一次唤醒。
        assert_eq!(
            s.socket_waiter_count(),
            1,
            "the surviving waiter must stay registered so the next ready event can wake it"
        );
        assert!(
            s.has_socket_waiter(9),
            "the socket still has a waiter ⇒ the scheduler must keep waiting for readiness"
        );
        // ⚠ 下一次就绪事件 ⇒ 轮到**它**。
        assert!(
            s.wake_socket_waiter(9),
            "the second ready event must wake the remaining waiter"
        );
        assert!(
            matches!(s.tasks[1].state, TaskState::Pending),
            "the surviving waiter must be woken by the next ready event"
        );
        assert_eq!(
            s.socket_waiter_count(),
            0,
            "nobody is waiting any more ⇒ the scheduler may stop waiting for readiness"
        );
    }

    /// [B-2] **同一任务在同一个 socket 上至多登记一次**。
    ///
    /// ⚠ 为什么：唤醒改成「只唤醒一个」之后，被唤醒的任务若发现没货会**再挂
    ///   一次** ⇒ 不去重 ⇒ 同一个任务在名单里出现两次 ⇒ 一次就绪事件把它**唤醒
    ///   两次**（第二次是空唤醒 ⇒ 落选者拿到 `NULL`）——惊群换了个形状而已。
    #[test]
    fn parking_the_same_task_twice_leaves_one_registration() {
        let mut s = Scheduler::new();
        let a = push_test_task(&mut s, 0);
        s.park_for_socket(a, 13);
        s.park_for_socket(a, 13);
        assert_eq!(
            s.socket_waiter_count(),
            1,
            "the same task must be registered at most once per socket"
        );
        assert!(
            s.wake_socket_waiter(13),
            "the socket is ready ⇒ somebody must wake"
        );
        assert_eq!(
            s.socket_waiter_count(),
            0,
            "the woken task must not stay registered — it would be woken twice"
        );
    }

    /// [N4] 取消/超时只能摘掉**自己**的等待登记 —— 同 socket 上的别人还得被唤醒。
    #[test]
    fn removing_one_waiter_keeps_the_others_registered() {
        let mut s = Scheduler::new();
        let a = push_test_task(&mut s, 0);
        let b = push_test_task(&mut s, 1);
        s.park_for_socket(a, 11);
        s.park_for_socket(b, 11);
        s.remove_socket_waiter(11, a);
        assert_eq!(
            s.socket_waiter_count(),
            1,
            "only the cancelled task's registration may be removed"
        );
        assert!(
            s.wake_socket_waiter(11),
            "the remaining waiter must still be woken"
        );
        assert!(
            matches!(s.tasks[1].state, TaskState::Pending),
            "the surviving waiter must be woken"
        );
    }
}
