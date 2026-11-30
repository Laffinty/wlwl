//! [SR-014 / SR-015 / SR-016] **`AWAIT` 驱动面 · 死锁判定与取消扫描** —— 契约。
//!
//! ## 它钉的是什么
//!
//! 三条并发语义缺陷都落在**同一张面**上：`AWAIT` 的驱动循环
//! （`scheduler_run_until_done_inner`）与作用域退出的那条路径
//! （`pop_scope`）。本文件逐条钉住修复后的**可观察行为**：
//!
//! | # | 形态 | 期望 |
//! |---|---|---|
//! | ① | 同 scope 两个兄弟各停泊在**独立**通道上、**无人 `AWAIT`** | `E0065`（§17.7 L1 严格态 ⇒ 退出码 1） |
//! | ② | 同上、但父**有** `AWAIT` | 仍是 `E0065`（既有行为不回归） |
//! | ③ | **单个**停泊方（不构成死锁） | 仍是 `E0053`（不误报） |
//! | ④ | 纯 `YIELD` 链 | 不报死锁（`YIELD` 互让不算死锁） |
//! | ⑤ | **互为对端**的同通道收发 | **不**报 `E0065`（§17.7 范围限制第 4 条） |
//! | ⑥ | 子任务停泊在通道上时被 `TASK_CANCEL` | 父 `AWAIT` 得 `ERR(kind="Cancelled")` |
//! | ⑦ | 目标停在通道上、**兄弟停在 socket 上**，客户端随后连上 | 正常跑完（SR-016：**不**误报 `E0053`） |
//!
//! ## 规范基线
//!
//! * 并发册 §17.7「死锁检测 L1」：同一 `SCOPE` 内 ≥ 2 个任务阻塞在通道操作上
//!   且不存在任何可推进的对端配对 ⇒ 死锁；默认（严格）⇒ `E0065` + 终止。
//! * 并发册 §17.1：`AWAIT` 的目标任务若永久阻塞在通道操作上**且无对端可唤醒**
//!   ⇒ `E0053`。
//! * 并发册 §17.8：「每轮调度前扫描待取消标记」+「已取消任务的 `AWAIT` 返回
//!   `ERR(kind="Cancelled", reason: <dict>)`」。
//!
//! ## 关于「退出码 1」
//!
//! `E0065` 是**宿主诊断**（不是 `ERR` 值）⇒ 求值器返回失败 ⇒ CLI 以**退出码
//! 1** 结束。本文件在**进程内**断言诊断码；退出码那一层由 CLI 侧的并发套件
//! （`wlwl-cli/tests/concurrency.rs`）钉着同一张读数。
//!
//! ## 负向验证
//!
//! 逐条把修复改回缺陷形态 ⇒ 对应用例**必红**：
//!
//! * ① ⇒ 把 `pop_scope` 里的 L1 判定删掉 ⇒ 读数从 `E0065` 变成「无诊断 +
//!   退出码 0」（那正是缺陷读数：只有两行 `unhandled task failure` 报告）。
//! * ② ⇒ 把 `detect_scope_deadlock_l1` 改回裸的 `detect_deadlock_l1` ⇒ ⑤ 变红。
//! * ③ / ④ ⇒ 任何把 L1 判据放宽到「≥ 1 个停泊方」或「不看等待原因」的改法
//!   ⇒ 这两条**变红**。
//! * ⑥ ⇒ 把每轮调度前的取消扫描去掉 ⇒ 读数从 `Cancelled` 变成 `E0053`。
//! * ⑦ ⇒ 把 `AWAIT` 驱动循环的 socket 分支改回「只看目标自身」⇒ 读数从
//!   `1` 变成 `E0053`（缺陷形态的实测读数）。

mod common;

use std::net::TcpStream;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;
use wlwl_eval::Evaluator;
use wlwl_value::Value;

fn scratch_dir() -> PathBuf {
    common::scratch("wlwl_await_deadlock")
}

/// 跑程序，失败即 panic（供期望成功的用例）。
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

/// 跑程序，取失败诊断的码（供期望失败的用例）。
fn err_code_of(src: &str) -> String {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(scratch_dir());
    let err = ev
        .eval(&ast)
        .expect_err("program must fail (this contract pins the failure)");
    err.diagnostic().code.as_str().to_string()
}

/// 两个兄弟各停泊在**独立**通道上、**无人 `AWAIT`**。
///
/// ⚠ 缺陷读数（SR-015 本体）：作用域退出时通道被强关 ⇒ 停泊方被唤醒成
///   `ERR(kind="ChannelClosed")` ⇒ stderr 两行 `unhandled task failure`
///   ⇒ **无 `E0065`**、退出码 **0** ⇒ 那正是「漏报诊断」。
/// 修复后：§17.7 L1 严格态 ⇒ `E0065`（⇒ CLI 退出码 1）。
///
/// ⚠ **确定性**：两个任务都在 `SCOPE` 体里 `SPAWN`，作用域退出前的第一次排干
///   必然把它们都跑到停泊态 ⇒ 「≥ 2 个停泊方」是**结构上**确定的，不靠运气。
#[test]
fn l1_deadlock_without_await_is_e0065() {
    let src = r#"
        SCOPE(FUN(() ,
            LET(ch1, CHANNEL_NEW(0));
            LET(ch2, CHANNEL_NEW(0));
            LET(_a, SPAWN(FUN(() , CHANNEL_RECV(ch1))));
            LET(_b, SPAWN(FUN(() , CHANNEL_RECV(ch2))));
            0
        ))
    "#;
    assert_eq!(
        err_code_of(src),
        "E0065",
        "无人 AWAIT 的同作用域双停泊必须是 §17.7 的 L1 死锁（E0065），\
         而非「漏报诊断 + 退出码 0」"
    );
}

/// 同上，但父任务**有** `AWAIT` ⇒ 仍是 `E0065`（既有行为不回归）。
///
/// 这条与 `lib.rs` 内嵌单测 `deadlock_simple_two_way_l1_detects` 同口径 ——
/// 修 SR-015 **不得**动 `AWAIT` 那条路径的读数。
#[test]
fn l1_deadlock_with_await_is_still_e0065() {
    let src = r#"
        SCOPE(FUN(() ,
            LET(ch1, CHANNEL_NEW(0));
            LET(ch2, CHANNEL_NEW(0));
            LET(h_a, SPAWN(FUN(() , CHANNEL_RECV(ch1))));
            LET(h_b, SPAWN(FUN(() , CHANNEL_RECV(ch2))));
            AWAIT(h_a)
        ))
    "#;
    assert_eq!(
        err_code_of(src),
        "E0065",
        "带 AWAIT 的同作用域双停泊必须仍是 E0065"
    );
}

/// **单个**停泊方 ⇒ 不构成死锁 ⇒ 落到 `E0053`（不误报）。
///
/// 与 `lib.rs` 内嵌单测 `deadlock_across_scope_not_detected_l1` 同口径。
#[test]
fn single_parked_task_is_still_e0053() {
    let src = r#"
        SCOPE(FUN(() ,
            LET(ch, CHANNEL_NEW(0));
            LET(h, SPAWN(FUN(() , CHANNEL_RECV(ch))));
            AWAIT(h)
        ))
    "#;
    assert_eq!(
        err_code_of(src),
        "E0053",
        "单个停泊方只是「等不到对端」⇒ E0053，不是死锁（不得误报 E0065）"
    );
}

/// 纯 `YIELD` 链 ⇒ **不**报死锁。
///
/// 与 `lib.rs` 内嵌单测 `no_false_positive_in_pure_yield_chain_l1` 同口径
/// （§17.7 范围限制第 3 条：「不检测纯 `YIELD` 互让」）。
#[test]
fn pure_yield_chain_is_not_a_deadlock() {
    let src = r#"
        LET(out,
            SCOPE(FUN(() ,
                LET(_a, SPAWN(FUN(() , YIELD())));
                LET(_b, SPAWN(FUN(() , YIELD())));
                42
            ))
        );
        out
    "#;
    assert_eq!(run_ok(src), Value::Integer(42), "纯 YIELD 链不得被判成死锁");
}

/// **互为对端**的同通道收发 ⇒ **不**报 `E0065`。
///
/// §17.7 范围限制第 4 条：「同一通道上互为对端的挂起收发双方**不**构成死锁」。
///
/// ⚠ 本条**同时**守着两件事：① 程序能正常跑完（收发真的配上了）；② 死锁判定
///   不把它算成死锁。判定里那条「互为对端排除」由 `lib.rs` 的
///   `exclude_mutual_channel_peers` 承担（与 runtime 侧 `detect_deadlock_l1`
///   的排除项**同一条规则** ⇒ 幂等）。
#[test]
fn mutual_channel_peers_are_not_a_deadlock() {
    let src = r#"
        LET(out,
            SCOPE(FUN(() ,
                LET(ch, CHANNEL_NEW(0));
                LET(_s, SPAWN(FUN(() , CHANNEL_SEND(ch, 1))));
                LET(_r, SPAWN(FUN(() , CHANNEL_RECV(ch))));
                0
            ))
        );
        out
    "#;
    let v = run_ok(src);
    assert!(
        !v.display().contains("E0065"),
        "互为对端的同通道收发不得报 E0065；got: {}",
        v.display()
    );
}

/// [SR-014] 子任务停泊在通道上时被 `TASK_CANCEL` ⇒ 父 `AWAIT` 得
/// `ERR(kind="Cancelled")`（**不是** `E0053`）。
///
/// ⚠ 缺陷读数：取消只置了 `cancel_requested` 标志、**没有任何观察者** ⇒
///   停泊方永远等不到唤醒 ⇒ `AWAIT` 驱动循环空转后落进 `E0053`
///   （「no peer task available to wake it (deadlock)」）。
/// 修复后：§17.8「每轮调度前扫描待取消标记」⇒ 停泊方被转成 `Cancelled`
///   ⇒ `AWAIT` 走既有的 `Awaited::Cancelled` 分支 ⇒ `ERR(kind="Cancelled")`。
///
/// ⚠ **确定性**：取消方任务排在被取消方**之后** ⇒ 排干时必然是
///   「先停泊、后取消」⇒ 取消标志一定落在停泊态上。
#[test]
fn cancel_scan_turns_a_parked_child_into_cancelled() {
    let src = r#"
        SCOPE(FUN(() ,
            LET(ch, CHANNEL_NEW(0));
            LET(h, SPAWN(FUN(() , CHANNEL_RECV(ch))));
            LET(_c, SPAWN(FUN(() , TASK_CANCEL(h))));
            LET(r, AWAIT(h));
            AT_K(ERR_PAYLOAD(r), "kind", "?")
        ))
    "#;
    assert_eq!(
        run_ok(src),
        Value::String("Cancelled".into()),
        "挂起中被 TASK_CANCEL 的任务，AWAIT 必须拿到 ERR(kind=\"Cancelled\")，\
         而不是 E0053"
    );
}

// ── SR-016：socket 兄弟在场时，AWAIT 驱动循环**不得**过早放弃 ──────────

/// socket 族共用一把进程内互斥锁（端口 / 句柄是进程级的 ⇒ 并发跑会互相干扰）。
fn socket_gate() -> std::sync::MutexGuard<'static, ()> {
    common::handle_guard::serial_gate()
}

/// 抢一个临时端口（先占后放，让操作系统挑一个空闲的）。
fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind an ephemeral port");
    let port = l.local_addr().expect("local addr").port();
    drop(l);
    port
}

/// 连上服务端 —— **必须带重试**（客户端线程与求值线程并行 ⇒ `connect()` 很可能
/// **早于**监听建立 ⇒ ECONNREFUSED）。
fn connect_with_retry(port: u16) -> Option<TcpStream> {
    for _ in 0..100 {
        if let Ok(s) = TcpStream::connect(("127.0.0.1", port)) {
            return Some(s);
        }
        thread::sleep(Duration::from_millis(20));
    }
    None
}

/// 夹具里**可替换**的监听端口令牌（缺省 `0` = 临时端口）。
const LISTEN_TOKEN: &str = r#"TCP_LISTEN("127.0.0.1", 0)"#;

/// [SR-016] 目标停在**通道**上、兄弟停在 **socket** 上 ⇒ `AWAIT` **不得**放弃。
///
/// 形状（缺陷形态）：一个 server 任务 `TCP_ACCEPT(l, 0)`（停泊在 socket、无截止
/// 时间），一个 worker 任务 `CHANNEL_RECV(ch)`（停泊在通道），父 `AWAIT(worker)`。
/// 客户端**随后**连上 ⇒ server 拿到连接 ⇒ 把值喂进通道 ⇒ worker 醒 ⇒ 收工。
///
/// ⚠ 缺陷读数：`AWAIT` 驱动循环只看**目标自身**是否停泊在 socket ⇒ 目标停在
///   通道上 ⇒ **直接 break** ⇒ 落进死锁判定 ⇒ `E0053`（**误报**：§17.1 的
///   E0053 前提是「无对端可唤醒」，而 socket 等待方**可被唤醒**）。
/// 修复后：与排干循环**同口径**（全局 `socket_waiter_count() > 0`）⇒ 继续等
///   I/O ⇒ 客户端连上 ⇒ 一切跑完 ⇒ 读数 `1`。
///
/// ⚠ **确定性**：客户端**先睡 300 ms** 再连 ⇒ 那时 server 任务**必然**已经
///   停在 socket 上（挂起是微秒级的事）⇒ 缺陷形态**必然**命中 ⇒ 不是「靠运气」。
#[test]
fn await_waits_when_a_sibling_is_parked_on_a_socket() {
    let _gate = socket_gate();
    let port = free_port();
    let src = r#"
        IMPORT("wlwl:std.net", ["TCP_LISTEN", "TCP_ACCEPT"]);
        LET(l, TCP_LISTEN("127.0.0.1", 0));
        LET(ch, CHANNEL_NEW(0));
        LET(out, SCOPE(FUN(() ,
            LET(_server, SPAWN(FUN(() ,
                LET(_conn, TCP_ACCEPT(l, 0));
                CHANNEL_SEND(ch, 1);
                0
            )));
            LET(_worker, SPAWN(FUN(() , CHANNEL_RECV(ch))));
            AWAIT(_worker)
        )));
        out
    "#
    .replace(LISTEN_TOKEN, &format!(r#"TCP_LISTEN("127.0.0.1", {port})"#));

    // 客户端线程：先睡 300 ms（让 server 任务挂上 socket），再连。
    let client = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        let _stream = connect_with_retry(port);
        // 握住连接一小会儿，让服务端把值喂进通道。
        thread::sleep(Duration::from_millis(500));
    });

    let v = run_ok(&src);
    client.join().expect("client thread");
    assert_eq!(
        v,
        Value::Integer(1),
        "同作用域还有 socket 停泊兄弟时，AWAIT 必须继续等 I/O（不得误报 E0053）"
    );
}
