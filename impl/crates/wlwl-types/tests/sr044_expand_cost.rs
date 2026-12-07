//! [SR-044] 并发契约分析的**展开次数**守卫。
//!
//! # 缺陷(SR-044 · P2 性能)
//!
//! `wlwl check` 的并发契约分析(`wlwl_types::check_concurrency_contract`)
//! 对**命名函数**做**指数路径**展开:一条 n 层的无环函数链
//!
//! ```text
//! f1(){f2();f2()} f2(){f3();f3()} … f_{n-1}(){f_n();f_n()}
//! ```
//!
//! 会让 `f_n` 的函数体被走查 **2^(n-1)** 次(全链合计 **2^n − 1** 次)
//! ⇒ 30 层链 ≈ **2^30 − 1 ≈ 1.07e9** 次函数体走查。
//! ⚠ **LSP 走同一条路径**,同样受害。
//!
//! # 修法
//!
//! **纯记忆化**:同一个 `(函数名, 深度, 气泡, 展开栈, 任务帧)` 组合只展开一次。
//! 记忆化**只改「算了几次」,不改「算出什么」** —— 本文件的后三个用例把
//! 「算出什么」也钉住(规则 ① 的诊断、规则 ② 的提示)。
//!
//! # 测法(照抄 `wlwl-eval/tests/complexity_cost_contract.rs` 的三条硬要求)
//!
//! ① **不用墙钟比值** —— 读数是「函数体被走查了多少次」这种**可复算**的量。
//! ② **计量点收在被测结构内部** —— 计量点在
//!    `ConcurrencyAnalyzer::expand_fn`(函数体**被走查**的地方),
//!    **不是**调用点。
//! ③ **带下界断言** —— 每条守卫都断言计数 **> 0**(确认计量点真被走到),
//!    否则「计数恒为 0」也会绿。
//!
//! # ⚠ 计数口径
//!
//! `named_fn_body_walks` 只数**按名展开**这条路径上的「函数体被走查」。
//! `SPAWN` / `SCOPE` / `TEST_BUBBLE` / `TIMEOUT` 的实参体**不在计数内**
//! —— 那四条路径每个调用点至多走查一次,不是 SR-044 的成本源。

use wlwl_parser::parse;
use wlwl_types::{
    check_concurrency_contract, concurrency_work_counters, reset_concurrency_work_counters,
    ConcurrencyFindings, SHARED_MUTABLE_BINDING,
};

/// 造一条 n 层的**无环**函数链:`f1` 调 `f2` 两次,`f2` 调 `f3` 两次,……
/// 最后一层的体是一条无害语句(不调任何命名函数)。
fn chain_src(n: usize) -> String {
    assert!(n >= 2, "chain must have at least two links");
    let mut s = String::new();
    for k in 1..=n {
        if k < n {
            s.push_str(&format!(
                "LET(f{k}, FUN(() , (f{}(); f{}())));\n",
                k + 1,
                k + 1
            ));
        } else {
            s.push_str(&format!("LET(f{k}, FUN(() , (LET(leaf, 0))));\n"));
        }
    }
    s.push_str("f1();\n");
    s
}

/// 跑一段源码,返回 `(规则 ① 的成员名, 规则 ② 的提示名, 展开工作量)`。
fn analyze(src: &str) -> (Vec<String>, Vec<String>, u64) {
    let ast = parse(src, "sr044.wll").expect("fixture must parse");
    reset_concurrency_work_counters();
    let f: ConcurrencyFindings = check_concurrency_contract(&ast);
    let work = concurrency_work_counters().named_fn_body_walks;
    let members = f
        .diags
        .iter()
        .map(|d| match &d.kind {
            wlwl_types::TypeDiagKind::HostSuspendOutsideTask { member } => member.clone(),
            other => panic!("unexpected diag kind: {other:?}"),
        })
        .collect::<Vec<_>>();
    let notices = f
        .notices
        .iter()
        .map(|n| n.name.to_string())
        .collect::<Vec<_>>();
    (members, notices, work)
}

// ── ① 守卫:30 层链的展开次数是**线性**,不是指数 ────────────────────

/// [SR-044] 30 层链 ⇒ 函数体只被走查 **30** 次(每层一次),不是 2^30 次。
///
/// ⚠ 这条守卫**锁住的是「不回到指数」**:上限给的是**线性**界(4n),
///   下限给的是「每层至少走查一次」(n)⇒ 计数恒 0 也绿不了,
///   而指数实现(2^n − 1)必然破上界。
#[test]
fn chain_of_thirty_expands_linearly_not_exponentially() {
    const N: usize = 30;
    let (_, _, work) = analyze(&chain_src(N));
    eprintln!("[SR-044] {N} 层链 ⇒ 命名函数体被走查 {work} 次");
    // ③ 下界:计量点真被走到(「计数恒 0」不许绿)。
    assert!(work > 0, "计量点没被走到:展开计数 = {work}");
    // 每层函数体至少走查一次。
    assert!(
        work >= N as u64,
        "每层函数体至少要走查一次:期望 ≥ {N},实得 {work}"
    );
    // 线性上界(指数实现 2^30 − 1 ≈ 1.07e9 必然破)。
    assert!(
        work <= 4 * N as u64,
        "展开次数必须是线性量级:期望 ≤ {},实得 {work}",
        4 * N
    );
    // 精确值:每层恰好走查一次。
    assert_eq!(work, N as u64, "30 层链应恰好走查 30 次函数体");
}

/// [SR-044] 链长翻倍 ⇒ 展开次数**不成比例**地涨(线性,不是指数)。
///
/// 这条守卫是**比例**判据:修好之前,`count(20) / count(10)` ≈ 1025 ⇒ 破界;
/// 修好之后 ≈ 2 ⇒ 在界内。它与上一条互补:上一条钉住「30 层」这一个点,
/// 这一条钉住「**趋势**」。
#[test]
fn chain_growth_is_linear_in_chain_length() {
    let (_, _, w10) = analyze(&chain_src(10));
    let (_, _, w20) = analyze(&chain_src(20));
    eprintln!("[SR-044] 10 层链 ⇒ {w10} 次;20 层链 ⇒ {w20} 次");
    assert!(w10 > 0 && w20 > 0, "计量点没被走到:({w10}, {w20})");
    assert!(
        w20 <= 4 * w10,
        "链长翻倍 ⇒ 展开次数不该按比例暴涨:count(10) = {w10},count(20) = {w20}"
    );
}

// ── ② 守卫:记忆化**不改「算出什么」** ─────────────────────────────

/// [SR-044] 规则 ①:链底部的宿主挂起点成员**照报**(一条不多、一条不少)。
///
/// ⚠ 修好之前,那个调用点会被走查 **4** 次(链上有 2 次分叉)⇒ 产出 4 条
///   同样的诊断 ⇒ 靠 `finish()` 的 (行,列,成员名) 去重才落回 1 条。
///   记忆化把它变成「只走查 1 次」⇒ **结果逐字相同**。
#[test]
fn rule1_diagnostic_through_a_chain_is_unchanged() {
    let (members, _, _) = analyze(concat!(
        "IMPORT(\"wlwl:std.net\", [\"TCP_RECV\"]);\n",
        "LET(f1, FUN(() , (f2(); f2())));\n",
        "LET(f2, FUN(() , (f3(); f3())));\n",
        "LET(f3, FUN(() , (TCP_RECV(0, 100, 1000))));\n",
        "SCOPE(FUN(() , SPAWN(FUN(() , f1()))));",
    ));
    assert_eq!(members, vec!["TCP_RECV".to_string()]);
}

/// [SR-044] 规则 ②:两个任务**各自**经链引用同一个模块顶层 `LET MUT`
/// ⇒ 共享可变绑定的提示**照报**。
///
/// ⚠ 这条用例钉住记忆化键里的**任务帧**那一维:两个任务帧对同一个函数的
///   展开**必须各走一遍**(规则 ② 的记账落点不同)⇒ 少了那一维,第二个
///   任务就**收不到**那个引用 ⇒ 这条提示会**消失**(漏报)。
#[test]
fn rule2_notice_through_a_chain_is_unchanged() {
    let (_, notices, _) = analyze(concat!(
        "LET MUT(counter, 0);\n",
        "LET(f1, FUN(() , (f2(); f2())));\n",
        "LET(f2, FUN(() , (SET(counter, 1))));\n",
        "SCOPE(FUN(() ,\n",
        "  LET(t1, SPAWN(FUN(() , f1())));\n",
        "  LET(t2, SPAWN(FUN(() , f1())))\n",
        "));",
    ));
    assert_eq!(notices, vec![SHARED_MUTABLE_BINDING.to_string()]);
}

/// [SR-044] 规则 ②:同一个任务里把同一个函数调两次**不算两个任务**
/// ⇒ 不出提示(记忆化不得凭空造出第二个任务实例)。
#[test]
fn rule2_does_not_invent_a_second_task_when_a_chain_repeats_a_call() {
    let (_, notices, _) = analyze(concat!(
        "LET MUT(counter, 0);\n",
        "LET(f1, FUN(() , (f2(); f2())));\n",
        "LET(f2, FUN(() , (SET(counter, 1))));\n",
        "SCOPE(FUN(() , LET(t1, SPAWN(FUN(() , f1())))));",
    ));
    assert!(
        notices.is_empty(),
        "只有一个任务实例 ⇒ 不该报共享可变绑定,实得 {notices:?}"
    );
}
