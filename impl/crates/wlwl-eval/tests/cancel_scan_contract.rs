//! [SR-014 / SR-015] **取消扫描** 与 **对端配对排除** 的契约测试。
//!
//! 规范基线：`docs/wlwl-spec-reference.md`（v1.0.4 合并镜像）并发册
//! §17.7（死锁检测 L1）、§17.8（公平性 / 可观测性 ——「取消扫描」）、
//! 附录 H.4.3（检查点观察取消）。
//!
//! ## 这张表钉的是什么
//!
//! | # | 缺陷 | 规范依据 |
//! |---|---|---|
//! | ① | **SR-014**｜§17.8 的「每轮调度前取消扫描」缺失 ⇒ 挂起中被 `TASK_CANCEL` 的任务**不生效** ⇒ 父任务 `AWAIT` 得到 **E0053**（"no peer task available to wake it (deadlock)"）而不是规范要的 **`ERR(kind="Cancelled")`** | §17.8「取消扫描」+ H.4.3 |
//! | ② | **SR-015**｜§17.7 的 L1 检测器缺「**同一通道上互为对端**的挂起收发双方**不**构成死锁」这一排除项 | §17.7 范围限制第 4 条 |
//! | ③ | **SR-015 / ③**｜作用域退出时的就绪泵**没有出口** ⇒ 作用域里有「**无截止时间**」的 socket 等待时程序**永不退出**（且异常展开途中已算出的诊断从未打印） | §17.1（子任务寿命不超过词法 `SCOPE`） |
//!
//! ## 体例
//!
//! * **行为层**用例走 `Evaluator`（端到端）；**机制层**用例直调
//!   `wlwl_eval::runtime::Scheduler`（把「机制」钉在**状态**上）。
//! * ⚠ 机制层用例是**必要**的：② 那条排除项描述的状态（同一通道上**同时**
//!   停着一个发送方与一个接收方）在**正常通道操作下不可达** —— `CHANNEL_SEND`
//!   见到停泊接收方会**直接交接**、`CHANNEL_RECV` 见到停泊发送方会**直接取走**
//!   ⇒ 两边不会同时停泊 ⇒ 端到端**构造不出**这个状态 ⇒ 只能在**机制层**钉。
//!
//! ## 负向验证
//!
//! 逐条把修复改回缺陷形态 ⇒ 对应用例**必红**（读数写在各例注释里）。

mod common;

use std::path::PathBuf;
use std::time::Duration;
use wlwl_eval::Evaluator;

/// 一次求值的结果。
#[derive(Debug, Clone)]
struct Outcome {
    /// 成功 ⇒ 值的 `display()`;失败 ⇒ 首条诊断的「码 消息」。
    value: String,
    /// 失败 ⇒ 全部诊断的「码 消息」(按报告顺序);成功 ⇒ 空。
    diagnostics: Vec<String>,
}

fn scratch_dir() -> PathBuf {
    common::scratch("wlwl_cancel_scan")
}

fn outcome(src: &str) -> Outcome {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(scratch_dir());
    match ev.eval(&ast) {
        Ok(v) => Outcome {
            value: v.display(),
            diagnostics: Vec::new(),
        },
        Err(e) => {
            let diagnostics: Vec<String> = e
                .diagnostics()
                .iter()
                .map(|d| {
                    if d.message.is_empty() {
                        d.code.as_str().to_string()
                    } else {
                        format!("{} {}", d.code.as_str(), d.message)
                    }
                })
                .collect();
            let value = diagnostics.first().cloned().unwrap_or_default();
            Outcome { value, diagnostics }
        }
    }
}

/// 在**另一个线程**里跑程序 ⇒ 主线程用 `recv_timeout` 兜底。
///
/// ⚠ 这是**挂死守卫**（防「测试永不结束」），**不是**行为判据 ——
///   真正的判据是「程序**跑完了**」这件事本身。
fn outcome_within(src: &str, budget: Duration) -> Option<Outcome> {
    let (tx, rx) = std::sync::mpsc::channel();
    let owned = src.to_string();
    std::thread::spawn(move || {
        let o = outcome(&owned);
        let _ = tx.send(o);
    });
    rx.recv_timeout(budget).ok()
}

// ─────────────────────────────────────────────────────────────────────
// ① SR-014｜§17.8「每轮调度前扫描待取消标记」
// ─────────────────────────────────────────────────────────────────────

/// **缺陷本体**：子任务**已经停泊在通道上**时，兄弟读门控通道后 `TASK_CANCEL(t)`
/// ⇒ 父任务 `AWAIT(t)` 必须得到 **`ERR(kind="Cancelled")`**。
///
/// 形状（与缺陷复现同款）：
/// * `t` 停泊在 `ch`（同步通道）上 —— `CHANNEL_RECV(ch)` 无对端 ⇒ 真挂起；
/// * `sib` 读 `gate`（容量 1 的缓冲通道）⇒ 拿到值后 `TASK_CANCEL(t)`；
/// * `p` 先 `CHANNEL_SEND(gate, 1)` 再 `AWAIT(t)` ⇒ 它是那个「父」。
///
/// ⚠ **判别性用例**：修复前 `AWAIT(t)` 落到 E0053（"no peer task available to
///   wake it (deadlock)"）⇒ 程序**以诊断终止**（退出码 1）；修复后 `t` 被扫描
///   置为 `Cancelled` ⇒ `AWAIT` 交出 `ERR(kind="Cancelled")` ⇒ 读数
///   **`"Cancelled"`**。
#[test]
fn a_parked_child_cancelled_by_a_sibling_awaits_as_cancelled() {
    let o = outcome(
        r#"LET(ch, CHANNEL_NEW(0));
LET(gate, CHANNEL_NEW(1));
SCOPE(FUN(() ,
    LET(t, SPAWN(FUN(() , CHANNEL_RECV(ch); 0)));
    LET(sib, SPAWN(FUN(() , CHANNEL_RECV(gate); TASK_CANCEL(t); 0)));
    LET(p, SPAWN(FUN(() ,
        CHANNEL_SEND(gate, 1);
        LET(r, AWAIT(t));
        AT_K(ERR_PAYLOAD(r), "kind", "?")
    )));
    LET(v, AWAIT(p));
    v
))"#,
    );
    assert_eq!(
        o.value, "Cancelled",
        "a task parked on a channel and then cancelled must surface \
         ERR(kind=\"Cancelled\") at the AWAIT call site — before the fix the \
         cancellation scan (§17.8) did not exist, so the AWAIT fell through \
         to E0053 \"no peer task available to wake it (deadlock)\""
    );
    assert_eq!(
        o.diagnostics,
        Vec::<String>::new(),
        "the cancellation must not surface as a diagnostic"
    );
}

/// **对照组**：取消**仍在 Pending**（还没开跑）的任务 ⇒ 仍是
/// `ERR(kind="Cancelled")` —— 修复**不得**回归这一形态。
///
/// ⚠ 这一条在修复前就**是**绿的（取消检查点路径本来就能处理 Pending 任务）
/// ⇒ 它是**回归守卫**，不是判别性用例。
#[test]
fn a_pending_child_cancelled_awaits_as_cancelled() {
    let o = outcome(
        r#"LET(ch, CHANNEL_NEW(0));
LET(gate, CHANNEL_NEW(1));
CHANNEL_SEND(gate, 1);
LET MUT(t2, 0);
SCOPE(FUN(() ,
    LET(t1, SPAWN(FUN(() , CHANNEL_RECV(gate); TASK_CANCEL(t2); 0)));
    SET(t2, SPAWN(FUN(() , CHANNEL_RECV(ch); 0)));
    LET(v, AWAIT(t2));
    AT_K(ERR_PAYLOAD(v), "kind", "?")
))"#,
    );
    assert_eq!(
        o.value, "Cancelled",
        "cancelling a still-Pending task must keep surfacing \
         ERR(kind=\"Cancelled\") — the cancel-scan must not regress this form"
    );
    assert_eq!(o.diagnostics, Vec::<String>::new());
}

// ─────────────────────────────────────────────────────────────────────
// ③ SHIELD 推迟的取消**不**被扫描提前取消（X-02 语义不回归）
// ─────────────────────────────────────────────────────────────────────

/// **SHIELD 推迟**：跨任务 `TASK_CANCEL(a)` 命中**正在自己 `SHIELD` 块内**的目标
/// ⇒ 取消**推迟** ⇒ 屏蔽块内读不到（`0`）、退出屏蔽块后才生效（`1`）。
///
/// ⚠ 这条同时钉住「扫描**看不见**被推迟的取消」：`SHIELD` 推迟走的是
///   `shield_pending_cancel` 槽，**从不**置 `cancel_requested` ⇒ 取消扫描
///   （§17.8）**看不见**它 ⇒ 不会把被屏蔽的任务提前打成终态。
///
/// ⚠ 形态与 `x02b_arrival_time_contract.rs` 的用例 ① 同款（回归守卫）。
#[test]
fn a_shield_deferred_cancel_is_not_applied_by_the_scan() {
    let o = outcome(
        r#"LET MUT(inside_read, -1);
LET MUT(after_read, -1);
LET(out, SCOPE(FUN(() ,
    LET MUT(bh, 0);
    LET(a, SPAWN(FUN(() ,
        LET(v, SHIELD(FUN(() ,
            LET(h, bh);
            AWAIT(h);
            SET(inside_read, IF(TASK_IS_CANCELLED(), 1, 0));
            0
        )));
        LET(_, v);
        SET(after_read, IF(TASK_IS_CANCELLED(), 1, 0));
        0
    )));
    SET(bh, SPAWN(FUN(() ,
        TASK_CANCEL(a);
        0
    )));
    LET(ra, AWAIT(a));
    LET(_, ra);
    0
)));
LET(_, out);
[inside_read, after_read]"#,
    );
    assert_eq!(
        o.value, "[0, 1]",
        "a SHIELD-deferred cancel must stay invisible inside the shield block \
         and fire at the shield exit — the cancel scan (§17.8) must not \
         cancel a shielded target early (it never sets `cancel_requested` \
         for a deferred cancel, so the scan cannot see it)"
    );
    assert_eq!(o.diagnostics, Vec::<String>::new());
}

// ─────────────────────────────────────────────────────────────────────
// ③ 作用域退出 + 「无截止时间」的 socket 等待 ⇒ 程序**能退出**
// ─────────────────────────────────────────────────────────────────────

/// **缺陷本体**：作用域里有一个**无截止时间**的 socket 等待
/// （`TCP_ACCEPT(l, 0)` —— `timeout_ms == 0` 即「无截止时间」）⇒ 作用域退出
/// 时的排干**必须**有出口 ⇒ 程序**能退出**。
///
/// ⚠ **依赖 `lib.rs` 面的接线**（就绪泵的出口）：`runtime.rs` 侧已提供状态
///   判据 [`wlwl_eval::runtime::Scheduler::readiness_pump_is_stalled`]，
///   **调用点**在 `lib.rs` 的排干循环里（`scheduler_run_until_idle` 的
///   socket / async 两个分支）—— 那处接线由 `lib.rs` 那一侧落地
///   （本 agent 的文件面只有 `runtime.rs`）。
///
/// ⚠ **判别性用例**：修复前程序**永不退出**（30 s 超时仍未结束 ⇒ 实测挂死）
///   ⇒ 本例的挂死守卫（`recv_timeout`）会拿到 `None`。
#[test]
fn a_scope_exit_with_a_deadline_free_socket_wait_can_exit() {
    let src = r#"IMPORT("wlwl:std.net", ["TCP_LISTEN", "TCP_ACCEPT"]);
LET(l, TCP_LISTEN("127.0.0.1", 0));
SCOPE(FUN(() ,
    SPAWN(FUN(() , TCP_ACCEPT(l, 0)));
    0
))"#;
    let got = outcome_within(src, Duration::from_secs(20));
    assert!(
        got.is_some(),
        "a scope holding a deadline-free socket wait must not hang the \
         program forever — the scope-exit drain needs an exit for the \
         readiness pump (§17.1: a child's lifetime must not exceed its scope)"
    );
    let o = got.expect("checked above");
    assert_eq!(
        o.value, "0",
        "the scope must return its own value after the drain gives up on the \
         socket wait"
    );
    assert_eq!(o.diagnostics, Vec::<String>::new());
}

/// **诊断必须能被打印**：作用域里既有「无截止时间」的 socket 等待、又有**算出来
/// 的诊断** ⇒ 程序**必须**结束**（诊断**不得**被挂死吞掉）。
///
/// ⚠ **依赖 `lib.rs` 面的接线**（就绪泵的出口，同上一例）—— 接线落地后本例
///   即为**判别性**用例（缺陷形态下程序挂死 ⇒ 守卫拿到 `None`）。
#[test]
fn a_diagnostic_is_not_swallowed_by_a_deadline_free_socket_wait() {
    let src = r#"IMPORT("wlwl:std.net", ["TCP_LISTEN", "TCP_ACCEPT"]);
LET(l, TCP_LISTEN("127.0.0.1", 0));
LET(v, SCOPE(FUN(() ,
    SPAWN(FUN(() , TCP_ACCEPT(l, 0)));
    +(1, "a")
)));
v"#;
    let got = outcome_within(src, Duration::from_secs(20));
    assert!(
        got.is_some(),
        "the program must terminate — the scope-exit drain must not wait \
         forever for a socket event that never comes"
    );
    let o = got.expect("checked above");
    assert_eq!(
        o.diagnostics.first().map(|s| s.as_str()),
        Some("E0030 +: cannot add integer and string"),
        "the diagnostic computed inside the scope must still be reported"
    );
}

// ─────────────────────────────────────────────────────────────────────
// 机制层（直调 `Scheduler`）—— §17.8 的取消扫描 与 §17.7 的对端配对排除
// ─────────────────────────────────────────────────────────────────────

use wlwl_eval::channel::Channel;
use wlwl_eval::runtime::{Direction, Scheduler, ScopeId, ShieldPolicy, TaskState};
use wlwl_eval::task::Task;
use wlwl_eval::{ChannelId, Env, TaskHandle, TaskId, Value, YieldReason};

/// 造一个「任务停泊在通道接收侧」的调度器状态。
///
/// 返回 `(调度器, 任务 id, 通道槽号)`。
fn scheduler_with_parked_receiver() -> (Scheduler, TaskId, usize) {
    let mut s = Scheduler::new();
    // 通道槽 0（同步通道 ⇒ 容量 0）。
    s.channels.push(Channel::new(ChannelId(0), 0, 0));
    let t = Task::new_pending(TaskId(0), 1, Value::Null, Env::new(), ScopeId(0));
    s.push_task(t);
    s.scopes[0].register_task(TaskHandle {
        id: TaskId(0),
        generation: 1,
    });
    // 停泊在接收侧 ⇒ `Suspended { ReceivingOn }` + 通道的接收方名单里有它。
    s.park_for_channel_op(TaskId(0), ChannelId(0), Direction::Recv, None);
    (s, TaskId(0), 0)
}

/// **SR-014 机制**：扫描待取消标记 ⇒ 把「停泊在通道上」的任务置为已取消，
/// **并清空它的等待登记**（H.4.3 逐字：「若 τ 停泊在通道 `ch` 上,清空它的
/// 等待登记」）。
///
/// ⚠ **判别性用例**：缺陷形态（扫描**不**存在 / **不清**等待登记）下，
///   任务**不会**变成 `Cancelled`、通道的等待名单**仍留着它** ⇒ 本例必红。
#[test]
fn the_scan_cancels_a_channel_parked_task_and_clears_its_wait_registration() {
    let (mut s, tid, slot) = scheduler_with_parked_receiver();
    // 取消请求（等价于 `TASK_CANCEL(t)`）。
    assert!(s.request_task_cancel(TaskHandle {
        id: tid,
        generation: 1
    }));
    assert!(s.tasks[0].cancel_requested);
    // 扫描前：任务仍是停泊态，通道的等待名单里有它。
    assert!(matches!(s.tasks[0].state, TaskState::Suspended { .. }));
    assert_eq!(s.channels[slot].receiver_waiters, vec![tid]);
    // 扫描 ⇒ 被置为 `Cancelled`，并**交回**它的 id。
    assert_eq!(
        s.scan_pending_cancellations(),
        vec![tid],
        "the scan must report the tasks it moved to the cancelled state"
    );
    assert!(
        matches!(s.tasks[0].state, TaskState::Cancelled),
        "a parked task with a pending cancel mark must become Cancelled"
    );
    assert!(
        s.channels[slot].receiver_waiters.is_empty(),
        "H.4.3: cancelling a task parked on a channel must clear its wait \
         registration — otherwise a later peer pairs with a dead task"
    );
}

/// **SHIELD 推迟的目标扫描**看不见**：`shield_pending_cancel` 那条槽
/// **从不**置 `cancel_requested` ⇒ 扫描不会把它提前取消（X-02 语义）。
#[test]
fn the_scan_leaves_a_shield_deferred_cancel_alone() {
    let (mut s, tid, slot) = scheduler_with_parked_receiver();
    // 目标在 `SHIELD` 块内 ⇒ 取消**推迟**（不置 `cancel_requested`）。
    s.tasks[0].shield_depth = 1;
    assert!(s.request_task_cancel_with_reason_policy(
        TaskHandle {
            id: tid,
            generation: 1
        },
        None,
        ShieldPolicy::Deferrable,
    ));
    assert!(
        s.tasks[0].shield_pending_cancel,
        "a deferred cancel must land in the task's own pending slot"
    );
    assert!(
        !s.tasks[0].cancel_requested,
        "a deferred cancel must NOT set `cancel_requested` — that is what \
         keeps the cancel scan (§17.8) from cancelling a shielded target"
    );
    assert!(
        s.scan_pending_cancellations().is_empty(),
        "the scan must not cancel a shielded (deferred) target"
    );
    assert!(matches!(s.tasks[0].state, TaskState::Suspended { .. }));
    assert_eq!(
        s.channels[slot].receiver_waiters,
        vec![tid],
        "a shielded target keeps its wait registration — it was not cancelled"
    );
}

/// **等子任务的停泊形态不受扫描影响**：X-02a / X-02b 钉着「**恢复后**读到
/// `TASK_IS_CANCELLED()` = 1」⇒ 那次取消**必须**由它**自己**恢复后的检查点
/// 观察 ⇒ 扫描**不得**提前把它打成终态。
#[test]
fn the_scan_leaves_an_awaiting_child_park_alone() {
    let mut s = Scheduler::new();
    for i in 0..2 {
        let t = Task::new_pending(TaskId(i), 1, Value::Null, Env::new(), ScopeId(0));
        s.push_task(t);
        s.scopes[0].register_task(TaskHandle {
            id: TaskId(i),
            generation: 1,
        });
    }
    // 任务 1 停在「等子任务 0」上，且带待取消标记。
    s.tasks[1].state = TaskState::suspended(YieldReason::AwaitingChild(TaskId(0)));
    s.tasks[1].cancel_requested = true;
    assert!(
        s.scan_pending_cancellations().is_empty(),
        "the scan must not cancel a task parked on `AwaitingChild` — the \
         cancellation has to be observed by the task itself after it resumes \
         (X-02a / X-02b)"
    );
    assert!(
        matches!(s.tasks[1].state, TaskState::Suspended { .. }),
        "the AwaitingChild park must survive the scan"
    );
}

/// **SR-015 机制**：§17.7 的 L1 排除项 —— 同一通道上**互为对端**的挂起收发
/// 双方**不**构成死锁。
///
/// ⚠ **判别性用例**：缺陷形态（L1 只数「同 scope 内停泊在通道上的任务数 ≥ 2」）
///   下 ⇒ 读数是 `Some([两个任务])` ⇒ 本例必红。
///
/// ⚠ 附一条**反向对照**：同向停泊（两个接收方）**没有**对端 ⇒ 仍**是**死锁
///   ⇒ 排除项**不得**把 L1 整体关掉。
#[test]
fn the_l1_detector_ignores_mutual_channel_peers() {
    let mut s = Scheduler::new();
    s.channels.push(Channel::new(ChannelId(0), 0, 0));
    for i in 0..2 {
        let t = Task::new_pending(TaskId(i), 1, Value::Null, Env::new(), ScopeId(0));
        s.push_task(t);
        s.scopes[0].register_task(TaskHandle {
            id: TaskId(i),
            generation: 1,
        });
    }
    // 一个停泊在发送侧、一个停泊在接收侧 —— **同一通道** ⇒ 互为对端。
    s.park_for_channel_op(
        TaskId(0),
        ChannelId(0),
        Direction::Send,
        Some(Value::Integer(1)),
    );
    s.park_for_channel_op(TaskId(1), ChannelId(0), Direction::Recv, None);
    assert!(
        s.detect_deadlock_l1(ScopeId(0)).is_none(),
        "§17.7: two parked peers on the same channel can be paired, so they \
         are NOT a deadlock — before the fix the L1 detector only counted \
         parked tasks and reported them"
    );

    // 反向对照：同向停泊（两个接收方）⇒ 没有对端 ⇒ 仍是死锁。
    let mut s2 = Scheduler::new();
    s2.channels.push(Channel::new(ChannelId(0), 0, 0));
    for i in 0..2 {
        let t = Task::new_pending(TaskId(i), 1, Value::Null, Env::new(), ScopeId(0));
        s2.push_task(t);
        s2.scopes[0].register_task(TaskHandle {
            id: TaskId(i),
            generation: 1,
        });
    }
    s2.park_for_channel_op(TaskId(0), ChannelId(0), Direction::Recv, None);
    s2.park_for_channel_op(TaskId(1), ChannelId(0), Direction::Recv, None);
    assert_eq!(
        s2.detect_deadlock_l1(ScopeId(0)),
        Some(vec![TaskId(0), TaskId(1)]),
        "two receivers on the same channel have no peer to wake them — that \
         IS an L1 deadlock and the exclusion must not swallow it"
    );
}

/// **SR-015 / ③ 机制**：就绪泵的**停滞**判据是**状态**判据。
///
/// * 「有人在等某个任务」⇒ **不**停滞（服务端的 accept 循环被 `AWAIT` 驱动
///   ⇒ 泵必须**继续等**就绪事件 —— 这条正常用途不得破坏）；
/// * 「没人等 + 运行队列空 + 没有就绪事件」⇒ 停滞 ⇒ 泵**必须**有出口。
#[test]
fn the_readiness_pump_stall_criterion_is_state_based() {
    let mut s = Scheduler::new();
    // 一个停在 socket 上的任务（无就绪事件）。
    let t = Task::new_pending(TaskId(0), 1, Value::Null, Env::new(), ScopeId(0));
    s.push_task(t);
    s.park_for_socket(TaskId(0), 4242);
    // 没人等 + 运行队列空 + 没有就绪事件 ⇒ 停滞。
    assert!(
        s.readiness_pump_is_stalled(),
        "no awaiter, empty run queue and no ready event ⇒ nothing can be \
         advanced ⇒ the readiness pump must have an exit"
    );
    // 「有人在等」⇒ **不**停滞（正常用途：等下一个连接到达）。
    s.awaiting_targets.insert(TaskId(0));
    assert!(
        !s.readiness_pump_is_stalled(),
        "while somebody is awaiting a task the pump must keep waiting for a \
         readiness event — the accept-loop use case must not break"
    );
    s.awaiting_targets.clear();
    // 运行队列里还有活 ⇒ **不**停滞。
    s.enqueue(TaskId(0));
    assert!(
        !s.readiness_pump_is_stalled(),
        "a non-empty run queue means there is still work to do"
    );
}
