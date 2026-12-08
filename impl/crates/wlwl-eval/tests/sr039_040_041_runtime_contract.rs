//! [SR-039 / SR-040 / SR-041] 运行期三条修复的**契约测试**。
//!
//! 规范基线:`docs/wlwl-spec-reference.md`(v1.0.4 合并镜像)并发册
//! §17.1(子任务寿命不超过词法 `SCOPE`)、§17.3(取消自顶向下传播)、
//! §17.8(每轮调度前的取消扫描)、附录 **H.4.3**(取消 ⇒ 清空等待登记)。
//!
//! ## 三条分别是什么
//!
//! | # | 缺陷 | 修法 | 判别层 |
//! |---|---|---|---|
//! | SR-039 | `cancel_suspended_task` 清了 socket / async / 定时器三张登记，**独缺通道** ⇒ 被取消的任务仍留在通道的等待名单里（可与已取消任务「配对」；同步通道里停泊发送方的值也留在 `sender_waiter_values` 里） | 按 `YieldReason` 调 `channel.remove_waiter` | 机制层 |
//! | SR-040 | 已取消的作用域里 `SPAWN` 出来的新任务**不继承取消** ⇒ 「先取消、再 spawn」可以躲开取消 | 新任务继承作用域的取消标志 | 行为层 + 机制层 |
//! | SR-041 | `force_cancel_scope_children` 的**非停泊**分支不唤醒依赖者（`AWAIT` 等待者）⇒ 等待者永远等不到结果 | 补一行 `wake_dependents` | 机制层 |
//!
//! ## 为什么 SR-039 的判别性用例在**机制层**
//!
//! 端到端**构造不出**「已被取消的任务仍留在通道等待名单里」这个状态:
//! `TASK_CANCEL` 走的是取消扫描那条路(`scan_pending_cancellations`),
//! 它**本来就会**清通道登记 ⇒ 端到端看到的一直是修好后的形态。
//! ⇒ 判别性读数只能钉在**机制层**(直调 `Scheduler`)，这与
//! `cancel_scan_contract.rs` 的体例一致（同一张表的另一半）。
//!
//! ## 负向验证
//!
//! 逐条把修复改回缺陷形态 ⇒ 对应用例**必红**（读数写在各例注释里）。

use wlwl_eval::channel::Channel;
use wlwl_eval::runtime::{Direction, Scheduler, Scope, ScopeId, TaskState};
use wlwl_eval::task::Task;
use wlwl_eval::{ChannelId, Env, Evaluator, TaskHandle, TaskId, Value, YieldReason};

// ─────────────────────────────────────────────────────────────────────
// 行为层:端到端跑一段 WLWL 源码
// ─────────────────────────────────────────────────────────────────────

/// 一次求值的结果。
#[derive(Debug, Clone)]
struct Outcome {
    /// 成功 ⇒ 值的 `display()`;失败 ⇒ 首条诊断的「码 消息」。
    value: String,
    /// 失败 ⇒ 全部诊断的「码 消息」(按报告顺序);成功 ⇒ 空。
    diagnostics: Vec<String>,
}

fn outcome(src: &str) -> Outcome {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new();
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

// ─────────────────────────────────────────────────────────────────────
// SR-040｜已取消的作用域里 `SPAWN` 的新任务**继承取消**
// ─────────────────────────────────────────────────────────────────────

/// **缺陷本体**：作用域被取消（`TASK_CANCEL_PARENT`）之后，在**同一个作用域里**
/// `SPAWN` 出来的新任务**必须**也是「已取消」的 —— 它的函数体**不许跑**。
///
/// 形状:
/// * 任务 `a` 在作用域里调 `TASK_CANCEL_PARENT()` ⇒ 该作用域被取消;
/// * `a` 紧接着 `SPAWN` 出一个任务 `b`,`b` 的函数体做 `SET(ran, 1)`;
/// * 作用域退出时排干 ⇒ `b` 会被调度。
///
/// ⚠ **判别性用例**:修前 `b` **照跑** ⇒ 读数 **`1`**;修后 `b` 在它的第一个
///   检查点(`run_one_task` 入口)就被取消 ⇒ 函数体没跑 ⇒ 读数 **`0`**。
#[test]
fn a_task_spawned_in_a_cancelled_scope_never_runs_its_body() {
    let o = outcome(
        r#"LET MUT(ran, 0);
SCOPE(FUN(() ,
    LET(a, SPAWN(FUN(() ,
        TASK_CANCEL_PARENT();
        SPAWN(FUN(() , SET(ran, 1); 0));
        0
    )));
    0
));
ran"#,
    );
    assert_eq!(
        o.value, "0",
        "a task spawned inside an already-cancelled scope must inherit the \
         cancellation — before the fix the scope's `cancelled` flag was read \
         but the new task was never cancelled, so 'cancel, then spawn' could \
         dodge the cancellation entirely (the body ran and `ran` became 1)"
    );
    assert_eq!(
        o.diagnostics,
        Vec::<String>::new(),
        "the inherited cancellation must not surface as a diagnostic"
    );
}

/// **对照组**:作用域**没**被取消时,`SPAWN` 出来的任务**照跑**
/// —— 继承取消**不得**蔓延到活着的作用域。
#[test]
fn a_task_spawned_in_a_live_scope_still_runs() {
    let o = outcome(
        r#"LET MUT(ran, 0);
SCOPE(FUN(() ,
    LET(a, SPAWN(FUN(() , SET(ran, 1); 0)));
    0
));
ran"#,
    );
    assert_eq!(
        o.value, "1",
        "a task spawned in a live scope must still run its body — the \
         inherited cancellation must not leak into scopes that were never \
         cancelled"
    );
    assert_eq!(o.diagnostics, Vec::<String>::new());
}

/// **机制层**:作用域的 `cancelled` 标志**必须**在**新任务进表的那一刻**就被读到。
///
/// ⚠ 这条钉的是「读标志的**时机**」:修前标志被读到了(`Scope::register_task`
///   返回 `was_cancelled`)但**返回值被丢弃** ⇒ 取消没落到新任务上。
#[test]
fn a_task_pushed_into_a_cancelled_scope_carries_the_cancel_flag() {
    let mut s = Scheduler::new();
    s.scopes[0].cancelled = true;
    let t = Task::new_pending(TaskId(0), 1, Value::Null, Env::new(), ScopeId(0));
    s.push_task(t);
    assert!(
        s.tasks[0].cancel_requested,
        "a task pushed into a cancelled scope must carry the cancel flag — \
         otherwise it runs its body to completion inside a cancelled scope"
    );

    // 对照组:活着的作用域 ⇒ 新任务**不带**取消标志。
    let mut s2 = Scheduler::new();
    let t2 = Task::new_pending(TaskId(0), 1, Value::Null, Env::new(), ScopeId(0));
    s2.push_task(t2);
    assert!(
        !s2.tasks[0].cancel_requested,
        "a task pushed into a live scope must NOT carry a cancel flag"
    );
}

// ─────────────────────────────────────────────────────────────────────
// SR-039｜取消 ⇒ 清空**通道**等待登记（H.4.3）
// ─────────────────────────────────────────────────────────────────────

/// 造一个「任务停泊在通道接收侧」的调度器状态。
fn scheduler_with_parked_receiver() -> (Scheduler, TaskId) {
    let mut s = Scheduler::new();
    // 通道槽 0(同步通道 ⇒ 容量 0)。
    s.channels.push(Channel::new(ChannelId(0), 0, 0));
    let t = Task::new_pending(TaskId(0), 1, Value::Null, Env::new(), ScopeId(0));
    s.push_task(t);
    s.scopes[0].register_task(TaskHandle {
        id: TaskId(0),
        generation: 1,
    });
    s.park_for_channel_op(TaskId(0), ChannelId(0), Direction::Recv, None)
        .expect("park");
    (s, TaskId(0))
}

/// **SR-039 机制**：取消一个停在**通道接收侧**的任务 ⇒ **它的等待登记被清空**。
///
/// 依据:并发册附录 **H.4.3** 逐字 ——「若 τ 停泊在通道 `ch` 上,清空它的
/// 等待登记」。
///
/// ⚠ **判别性用例**:修前 `cancel_suspended_task` 只清 socket / async / 定时器
///   三张登记 ⇒ 通道的 `receiver_waiters` 里**仍留着**这个已 `Cancelled` 的
///   任务 ⇒ 本例必红。
#[test]
fn cancelling_a_channel_parked_receiver_clears_its_wait_registration() {
    let (mut s, tid) = scheduler_with_parked_receiver();
    assert_eq!(s.channels[0].receiver_waiters, vec![tid]);
    assert!(s.cancel_suspended_task(tid));
    assert!(matches!(s.tasks[0].state, TaskState::Cancelled));
    assert!(
        s.channels[0].receiver_waiters.is_empty(),
        "H.4.3: cancelling a task parked on a channel must clear its wait \
         registration — before the fix the channel kept the dead task in its \
         waiter list, so a later peer would pair with a dead task"
    );
}

/// **SR-039 机制(同步通道 buf 残留值)**:取消一个停在**通道发送侧**的任务 ⇒
/// 它**要发的那个值**也必须从通道里消失。
///
/// ⚠ 同步通道(容量 0)没有地方放停泊发送方的值 ⇒ 值寄存在通道的
///   `sender_waiter_values` 里 ⇒ 发送方被取消而登记不清 ⇒ 那个值**留在通道里**
///   ⇒ 后来者会收到一个「本不该存在」的值。
///
/// ⚠ **判别性用例**:修前 `sender_waiters` 与 `sender_waiter_values` **都留着**
///   这个死任务 ⇒ 本例必红。
#[test]
fn cancelling_a_channel_parked_sender_drops_its_residual_value() {
    let mut s = Scheduler::new();
    s.channels.push(Channel::new(ChannelId(0), 0, 0));
    let t = Task::new_pending(TaskId(0), 1, Value::Null, Env::new(), ScopeId(0));
    s.push_task(t);
    s.scopes[0].register_task(TaskHandle {
        id: TaskId(0),
        generation: 1,
    });
    s.park_for_channel_op(
        TaskId(0),
        ChannelId(0),
        Direction::Send,
        Some(Value::Integer(42)),
    )
    .expect("park");
    assert_eq!(s.channels[0].sender_waiters, vec![TaskId(0)]);
    assert_eq!(s.channels[0].sender_waiter_values.len(), 1);

    assert!(s.cancel_suspended_task(TaskId(0)));
    assert!(
        s.channels[0].sender_waiters.is_empty(),
        "the cancelled sender must be removed from the channel's send-waiter list"
    );
    assert!(
        s.channels[0].sender_waiter_values.is_empty(),
        "the cancelled sender's value must not stay resident in the channel — \
         a later receiver would otherwise get a value that was never \
         legitimately delivered"
    );
}

/// **SR-039 机制(幽灵交接)**:被取消的任务**不再**是「可配对的对端」。
///
/// 通道的等待名单里若还留着这个死任务,对端来配对时会把值交给一个**没人接收**
/// 的任务 ⇒ 那个值凭空消失。
///
/// ⚠ **判别性用例**:修前 `pop_channel_op_waiter` 仍能弹出这个死任务 ⇒ 本例必红。
#[test]
fn a_cancelled_parked_task_is_not_offered_as_a_peer() {
    let (mut s, tid) = scheduler_with_parked_receiver();
    assert!(s.cancel_suspended_task(tid));
    assert!(
        s.pop_channel_op_waiter(ChannelId(0), Direction::Recv)
            .is_none(),
        "a cancelled task must not be handed out as a channel peer — the \
         value would be handed to a dead task and lost"
    );
}

/// **SR-039 机制(真实调用点)**:作用域退出时的**硬清理**
/// (`force_cancel_scope_children`)走的就是 `cancel_suspended_task`
/// ⇒ 停在通道上的子任务被收尾时,它的通道登记**也**必须被清。
///
/// 依据:并发册 §17.1「子任务寿命不超过词法 `SCOPE`」+ 附录 H.4.3。
#[test]
fn the_scope_exit_hard_cleanup_clears_the_channel_wait_registration() {
    let mut s = Scheduler::new();
    s.channels.push(Channel::new(ChannelId(0), 0, 0));
    let t = Task::new_pending(TaskId(0), 1, Value::Null, Env::new(), ScopeId(0));
    s.push_task(t);
    s.scopes[0].register_task(TaskHandle {
        id: TaskId(0),
        generation: 1,
    });
    s.park_for_channel_op(
        TaskId(0),
        ChannelId(0),
        Direction::Send,
        Some(Value::Integer(7)),
    )
    .expect("park");

    let forced = s.force_cancel_scope_children(ScopeId(0));
    assert_eq!(forced, 1, "the parked child must be force-cancelled");
    assert!(
        s.channels[0].sender_waiters.is_empty() && s.channels[0].sender_waiter_values.is_empty(),
        "the scope-exit hard cleanup must clear the channel wait registration \
         of the child it cancels — before the fix the dead child stayed in the \
         channel's waiter list (and its value stayed in the channel)"
    );
}

/// **行为层(回归守卫)**:作用域里有一个停在**同步通道**上的子任务 ⇒ 程序
/// **必须**跑完（作用域退出收尾它）⇒ 不许挂死。
///
/// ⚠ 这条在修前就绿（收尾本身是好的）⇒ 它守的是「这次改动没把作用域退出
///   弄挂」。
#[test]
fn a_scope_with_a_channel_parked_child_still_terminates() {
    let o = outcome(
        r#"LET(ch, CHANNEL_NEW(0));
SCOPE(FUN(() ,
    LET(t, SPAWN(FUN(() , CHANNEL_SEND(ch, 1); 0)));
    0
));
0"#,
    );
    assert_eq!(o.value, "0");
    assert_eq!(o.diagnostics, Vec::<String>::new());
}

// ─────────────────────────────────────────────────────────────────────
// SR-041｜`force_cancel_scope_children` 的**非停泊**分支要唤醒依赖者
// ─────────────────────────────────────────────────────────────────────

/// **SR-041 机制**：作用域硬清理把一个**非停泊**的子任务打成 `Cancelled` 时,
/// **等它的人**（`AWAIT` 等待者,`Suspended { AwaitingChild }`）必须被唤醒。
///
/// ⚠ **判别性用例**:修前那一支只置了终态、**没有** `wake_dependents`
///   ⇒ 等待者**永远**停在 `AwaitingChild` ⇒ `AWAIT` 拿不到结果 ⇒ 本例必红。
///
/// ⚠ **当前不可达**:作用域退出的排干是**两轮**的(第一轮
///   `scan_pending_cancellations` 已经把停泊的转成终态)⇒ 走到这一支的任务
///   已经不是停泊态。本用例是**防御性**的:它把「非停泊分支也必须唤醒依赖者」
///   这条契约钉住,将来若排干顺序变了(只剩一轮),它就是唯一的守护。
#[test]
fn the_force_cleanup_wakes_the_dependent_of_a_non_parked_child() {
    let mut s = Scheduler::new();
    // 等待者住在**另一个**作用域里(它不是被清理的那个作用域的子任务)
    // ⇒ 硬清理只动子任务 0。
    s.scopes.push(Scope::new(ScopeId(1), Some(ScopeId(0))));
    let child = Task::new_pending(TaskId(0), 1, Value::Null, Env::new(), ScopeId(0));
    s.push_task(child);
    s.scopes[0].register_task(TaskHandle {
        id: TaskId(0),
        generation: 1,
    });
    let waiter = Task::new_pending(TaskId(1), 1, Value::Null, Env::new(), ScopeId(1));
    s.push_task(waiter);
    s.scopes[1].register_task(TaskHandle {
        id: TaskId(1),
        generation: 1,
    });
    // 子任务 0:**非停泊**（正在跑）⇒ 走硬清理的「非停泊」那一支。
    s.tasks[0].state = TaskState::Running;
    // 任务 1 停在「等子任务 0」上。
    s.tasks[1].state = TaskState::suspended(YieldReason::AwaitingChild(TaskId(0)));

    let forced = s.force_cancel_scope_children(ScopeId(0));
    assert_eq!(forced, 1);
    assert!(matches!(s.tasks[0].state, TaskState::Cancelled));
    assert!(
        !matches!(s.tasks[1].state, TaskState::Suspended { .. }),
        "the task awaiting the cancelled child must be woken — before the fix \
         the non-parked branch of the hard cleanup set the terminal state \
         without waking dependents, so the AWAIT waiter waited forever"
    );
    assert!(
        s.run_queue.contains(&TaskId(1)),
        "the woken dependent must be re-queued"
    );
}

/// **对照组(回归守卫)**:**停泊**那一支**本来就会**唤醒依赖者
/// (`cancel_suspended_task` 内部有 `wake_dependents`)—— 本次改动**不得**回归它。
#[test]
fn the_force_cleanup_wakes_the_dependent_of_a_parked_child() {
    let mut s = Scheduler::new();
    s.channels.push(Channel::new(ChannelId(0), 0, 0));
    // 等待者住在**另一个**作用域里(它不是被清理的那个作用域的子任务)。
    s.scopes.push(Scope::new(ScopeId(1), Some(ScopeId(0))));
    let child = Task::new_pending(TaskId(0), 1, Value::Null, Env::new(), ScopeId(0));
    s.push_task(child);
    s.scopes[0].register_task(TaskHandle {
        id: TaskId(0),
        generation: 1,
    });
    let waiter = Task::new_pending(TaskId(1), 1, Value::Null, Env::new(), ScopeId(1));
    s.push_task(waiter);
    s.scopes[1].register_task(TaskHandle {
        id: TaskId(1),
        generation: 1,
    });
    // 子任务 0 停在通道上 ⇒ 走「停泊」那一支。
    s.park_for_channel_op(TaskId(0), ChannelId(0), Direction::Recv, None)
        .expect("park");
    // 任务 1 停在「等子任务 0」上。
    s.tasks[1].state = TaskState::suspended(YieldReason::AwaitingChild(TaskId(0)));

    let forced = s.force_cancel_scope_children(ScopeId(0));
    assert_eq!(forced, 1);
    assert!(
        !matches!(s.tasks[1].state, TaskState::Suspended { .. }),
        "the parked branch of the hard cleanup must keep waking dependents"
    );
}
