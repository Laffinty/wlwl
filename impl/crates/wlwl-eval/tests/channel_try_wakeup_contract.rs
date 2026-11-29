//! [SR-003 修复 2026-11-30] **TRY_* 唤醒契约**:`CHANNEL_TRY_SEND` /
//! `CHANNEL_TRY_RECV` 成功臂摘出停泊对端后,必须走
//! `Scheduler::wake_channel_op_waiter`(Suspended → Pending + enqueue),
//! 对端**真正重跑**。
//!
//! ## 它钉的是什么
//!
//! 并发册 §17.2.1(配对成功的**双方**都被标记为**就绪**)+ 附录
//! H.3.5 / H.3.6(恢复半 `τ.state := pending`)。HEAD(6017344)的两条 TRY
//! 成功臂摘出对端(`pop_*_waiter`)后只 `enqueue` 不转任务状态 ⇒ 被唤醒方
//! 仍处 `Suspended` ⇒ `run_one_task` 的 `begin_run` 拒跑
//! (`runtime.rs` begin_run 对 Suspended 返回 None)⇒ 任务被弹出运行队列后
//! 被跳过 —— **既不在等待名单、也不在就绪态、再无唤醒路径可达**。本契约表
//! 钉住修复后的四个面:
//!
//! 1. **TRY_SEND 唤醒停泊接收方**(第 1 例):接收方在空缓冲通道上停泊,
//!    主线 `CHANNEL_TRY_SEND(ch, 99)` 成功 ⇒ 接收方重跑、把 99 写进共享
//!    `LET MUT` cell ⇒ `AWAIT` 后 `cell == 99`;
//! 2. **TRY_RECV 唤醒停泊发送方**(第 2 例):缓冲已满、发送方停泊,
//!    主线 `CHANNEL_TRY_RECV(ch)` 取走缓冲值 ⇒ 发送方重跑、其 2 落进缓冲
//!    ⇒ 再 `RECV` 得到 **2**;
//! 3. **WouldBlock 语义不动**(第 3、4 例):同步通道无停泊对端 / 缓冲满
//!    且无停泊对端 ⇒ `CHANNEL_TRY_SEND` 仍 **FALSE**(实测两构建一致);
//! 4. **closed 语义不动**(第 5 例):对已关闭通道 `CHANNEL_TRY_SEND`
//!    仍 **E0054**(`tests/` 此前只钉了「停泊发送方被**关闭**唤醒后其
//!    `SEND` 报 E0054」(x01)与「TRY_SEND 填缓冲」形态,没有
//!    「直接 TRY 一个 closed 通道」的契约)。
//!
//! ## 设计要点(判别性与重跑安全)
//!
//! ⚠ **对端任务体必须「从段首重跑安全」**:通道唤醒的恢复粒度是
//! **整个任务体从头重执行**(段只在 YIELD 处切分)⇒ 对端体里任何
//! 「目标通道操作之外」的通道语句(例如先用 cap-0 sync 握手再停到目标上)
//! 会在重跑时**再次执行并重新停泊** ⇒ 在**修复后的代码上也搁浅**
//! (实测:两级 sync 握手形态在修复树上同样 E0053 —— 那是形态自身的错,
//! 不是 SR-003)。⇒ 两例的对端体**只含目标通道操作**。
//!
//! ⚠ **单层 gate 足以保证停泊**:主线 `AWAIT(g)` 的驱动循环每轮
//! **按 spawn 顺序排干运行队列** ⇒ 先 spawn 的对端必然先跑、停泊在目标
//! 通道上,然后 gate 完成、主线恢复(实测 trace:h 的首条语句在
//! `gate-done` 之前执行)⇒ TRY 出手时「摘出停泊对端」的臂必然命中。
//!
//! ## 负向验证
//!
//! 把两处 `wake_channel_op_waiter(tid)` 退回
//! `channel_reenqueue_woken(ev, woken)`(裸 `enqueue`)⇒ 第 1、2 例**必红**:
//! 对端被摘出后仍 Suspended ⇒ `AWAIT(h)` 的驱动循环把它弹出后跳过 ⇒
//! 死锁检测 **E0053**(`run_ok` panic),共享值永不落地。
//! **缺陷形态实测读数**(HEAD = 6017344 源码经 `git archive` 导出后独立
//! 构建;⚠ `impl/target/debug/wlwl.exe`(2026-11-30 00:40 构建)经探针
//! 判定**SR-003 已修、SR-002 未修**,不能作 SR-003 的负向证据 ——
//! 判据:同一单 gate 形态在该二进制上全绿,而 6017344 导出构建上红):
//!
//! * 第 1 例形态:打印 `TRUE`(TRY_SEND 自身成功)后 `AWAIT(h)` ⇒
//!   `error[E0053]: AWAIT task 0 is suspended on a channel op; no peer
//!   task available to wake it (deadlock)`,**exit 1**;cell 永不被写;
//! * 第 2 例形态:打印 `1`(TRY_RECV 取走缓冲值)后 `AWAIT(h)` ⇒ 同型
//!   **E0053**、**exit 1**;发送方的 2 永不入缓冲,末尾 `RECV` 永不达;
//! * 第 3~5 例对照面在缺陷构建与修复构建上读数逐字节相同 ⇒ 它们是
//!   **回归守卫**。
//!
//! 复原后本文件逐字节一致。

mod common;

use std::path::PathBuf;
use wlwl_eval::Evaluator;
use wlwl_value::Value;

fn scratch_dir() -> PathBuf {
    common::scratch("wlwl_try_wakeup")
}

/// 跑程序,失败即 panic(供期望成功的用例)。
fn run_ok(src: &str) -> Value {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(scratch_dir());
    ev.eval(&ast).unwrap_or_else(|e| {
        panic!(
            "program must run, got {}: {}",
            e.diagnostic().code.as_str(),
            e.diagnostic().message
        )
    })
}

/// 跑程序,取失败诊断的码(供期望 E0054 的用例)。
fn err_code_of(src: &str) -> String {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(scratch_dir());
    let err = ev
        .eval(&ast)
        .expect_err("program must fail (this contract pins the failure)");
    err.diagnostic().code.as_str().to_string()
}

/// 例 1 · [SR-003 本体] TRY_SEND 唤醒停泊接收方 ⇒ 对端**真正重跑**。
///
/// 接收方体 = `RECV(ch); SET(cell, v); 0`(单通道操作 ⇒ 从段首重跑安全):
/// 主线 `AWAIT(g)` 期间它停泊在 cap-1 空缓冲上;`CHANNEL_TRY_SEND(ch, 99)`
/// 成功臂摘出它 ⇒ 修后走 `wake_channel_op_waiter` ⇒ 它重跑、`RECV` 拿到
/// 缓冲里的 99、写进共享 `LET MUT` cell ⇒ `AWAIT(h)` 完成、`cell == 99`。
///
/// 修复前:裸 `enqueue` 后仍 Suspended ⇒ `begin_run` 拒跑 ⇒ `AWAIT(h)`
/// 得 E0053、cell 永远是 0(值 99 滞留缓冲)。
#[test]
fn try_send_wakes_parked_receiver_which_then_runs() {
    let src = r#"
        LET MUT(cell, 0);
        LET(out, SCOPE(FUN(()
            , LET(ch, CHANNEL_NEW(1))
            ; LET(h, SPAWN(FUN(()
                , LET(v, CHANNEL_RECV(ch))
                ; SET(cell, v)
                ; 0
            )))
            ; LET(g, SPAWN(FUN(() , 0)))
            ; LET(_, AWAIT(g))
            ; CHANNEL_TRY_SEND(ch, 99)
            ; LET(r, AWAIT(h))
            ; LET(_, r)
            ; cell
        )));
        out
    "#;
    assert_eq!(run_ok(src), Value::Integer(99));
}

/// 例 2 · [SR-003 本体] TRY_RECV 唤醒停泊发送方 ⇒ 对端重跑、值落进缓冲。
///
/// 缓冲先填 1(cap-1 满)⇒ 发送方体 = `SEND(ch, 2)`(单通道操作 ⇒ 重跑
/// 安全:重跑时缓冲已被 TRY_RECV 腾空,SEND 直接成功)在 `AWAIT(g)` 期间
/// 停泊;主线 `CHANNEL_TRY_RECV(ch)` 取走缓冲的 1、成功臂摘出停泊发送方
/// ⇒ 修后它重跑、把 2 落进缓冲 ⇒ 末尾 `CHANNEL_RECV(ch)` 读到 **2**。
///
/// 修复前:发送方搁浅 ⇒ `AWAIT(h)` 得 E0053;即使绕过 AWAIT,缓冲里也
/// 不会有 2(它只存在于被摘出的发送方的重跑段里)。
#[test]
fn try_recv_wakes_parked_sender_which_then_enqueues() {
    let src = r#"
        LET(out, SCOPE(FUN(()
            , LET(ch, CHANNEL_NEW(1))
            ; CHANNEL_TRY_SEND(ch, 1)
            ; LET(h, SPAWN(FUN(() , CHANNEL_SEND(ch, 2))))
            ; LET(g, SPAWN(FUN(() , 0)))
            ; LET(_, AWAIT(g))
            ; LET(picked, CHANNEL_TRY_RECV(ch))
            ; LET(_, picked)
            ; LET(r, AWAIT(h))
            ; LET(_, r)
            ; CHANNEL_RECV(ch)
        )));
        out
    "#;
    assert_eq!(run_ok(src), Value::Integer(2));
}

/// 例 3 · 对照面(同步通道):cap-0 通道、无停泊对端 ⇒ TRY_SEND **FALSE**。
///
/// WouldBlock 语义**不变**:修复只准改「成功臂如何唤醒对端」,
/// 不准把「没有对端」变成成功或阻塞。
#[test]
fn try_send_on_sync_channel_without_parked_peer_is_false() {
    let src = r#"
        LET(ch, CHANNEL_NEW(0));
        CHANNEL_TRY_SEND(ch, 1)
    "#;
    assert_eq!(run_ok(src), Value::Boolean(false));
}

/// 例 4 · 对照面(缓冲通道):缓冲满、无停泊对端 ⇒ TRY_SEND **FALSE**。
#[test]
fn try_send_into_full_buffer_without_parked_peer_is_false() {
    let src = r#"
        LET(ch, CHANNEL_NEW(1));
        CHANNEL_TRY_SEND(ch, 1);
        CHANNEL_TRY_SEND(ch, 2)
    "#;
    assert_eq!(run_ok(src), Value::Boolean(false));
}

/// 例 5 · 对照面(closed):对已关闭通道 TRY_SEND 仍 **E0054**。
///
/// `builtin_channel_try_send` 的 `TryResult::Closed` 臂与修复无关,
/// 不得被顺手动掉。
#[test]
fn try_send_on_closed_channel_is_e0054() {
    let src = r#"
        LET(ch, CHANNEL_NEW(1));
        CHANNEL_CLOSE(ch);
        CHANNEL_TRY_SEND(ch, 1)
    "#;
    assert_eq!(err_code_of(src), "E0054");
}
