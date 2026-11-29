//! [SR-001 修复 2026-11-29] **闭包可变性契约**：可变性**建绑定时定、永不变**。
//!
//! ## 它钉的是什么
//!
//! v1.0.4 语言册 §3.3：「可变标志一经设定不再改变」——**没有** closure-capture
//! upgrade（v0.4/v0.6 时代的 E-CloCap「首调升级」已移除，见 `invoke_closure`
//! 与 `run_task_segments` 的注释）。本契约表钉住修复后的四个面：
//!
//! 1. **调用过闭包之后**，顶层对不可变绑定的 `SET` 仍报 `E0024`
//!    （修复前的缺陷恰好从「现有测试都不覆盖这个形态」漏进来 ⇒
//!    那条盲区由本文件第 1 例补上）；
//! 2. **任务体**（SPAWN 首段）对不可变捕获的 `SET` 同样 `E0024`
//!    —— 跨任务不发明新可见性规则（与 `c7_*` 内嵌系列同口径）；
//! 3. 经 **StdHost 回调通道**（`MAP` 的 `f`，走 `invoke_closure` 漏斗）
//!    的 `SET` 同样 `E0024`；
//! 4. `LET MUT` 捕获照常共享（对照面：修复**不得**影响合法的可变捕获）。
//!
//! ## 负向验证
//!
//! 把 `invoke_closure` / `run_task_segments` 的升级循环加回去 ⇒ 第 1~3 例**必红**
//! （它们在缺陷形态下分别是「成功改写」「=2」「成功改写」）。
//! 复原后本文件逐字节一致。

mod common;

use std::path::PathBuf;
use wlwl_eval::Evaluator;
use wlwl_value::Value;

fn scratch_dir() -> PathBuf {
    common::scratch("wlwl_closure_mut")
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

/// 跑程序，取失败诊断的码（供期望 E0024 的用例）。
fn err_code_of(src: &str) -> String {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(scratch_dir());
    let err = ev
        .eval(&ast)
        .expect_err("program must fail (this contract pins the failure)");
    err.diagnostic().code.as_str().to_string()
}

/// 例 1 · SR-001 原复现：**调用过闭包后**，顶层 `SET` 不可变捕获绑定 ⇒ E0024。
///
/// 修复前：`invoke_closure` 的升级循环把共享 cell 翻成可变 ⇒ 打印 2、exit 0。
/// 修复后：`E0024`。这正是「现有测试都不覆盖此形态」的那条盲区。
#[test]
fn call_then_set_on_immutable_capture_is_e0024() {
    let src = r#"
        LET(x, 1);
        LET(f, FUN((), x));
        LET(_, f());
        SET(x, 2)
    "#;
    assert_eq!(err_code_of(src), "E0024");
}

/// 例 2 · 任务体（SPAWN 首段走 `run_task_segments`）对不可变捕获的 `SET` ⇒ E0024。
///
/// 形状即原 `c7_child_set_on_captured_let_upgrades_like_single_task`（该内嵌
/// 用例已同步翻转为 E0024）；跨任务与单任务同一条路径。
#[test]
fn task_body_set_on_captured_immutable_is_e0024() {
    let src = "SCOPE(FUN(() , LET(x, 1); LET(h, SPAWN(FUN(() , SET(x, 2)))); AWAIT(h); x));";
    assert_eq!(err_code_of(src), "E0024");
}

/// 例 3 · 经 **StdHost 回调通道**（`MAP` 的 `f` ⇒ `call_with_tokens` ⇒
/// `invoke_closure` 漏斗）对不可变捕获的 `SET` ⇒ E0024（硬诊断经
/// `kernel_map` 的 `?` 原样上抛——回调通道不是升级的藏身处）。
#[test]
fn set_via_std_callback_closure_is_e0024() {
    let src = r#"
        IMPORT("wlwl:std.collection", ["MAP"]);
        LET(s, 0);
        LET(_, MAP([1, 2, 3], FUN((v), SET(s, v))));
        s
    "#;
    assert_eq!(err_code_of(src), "E0024");
}

/// 例 4 · 对照面：`LET MUT` 捕获 + 闭包内 `SET` ⇒ 正常写、父作用域可见。
///
/// 修复**不得**影响合法的可变捕获（`c7_child_set_on_let_mut_is_visible_to_parent`
/// 的单任务版）。
#[test]
fn let_mut_capture_set_is_visible_to_parent() {
    let src = r#"
        LET MUT(x, 1);
        LET(f, FUN((), SET(x, 5)));
        LET(_, f());
        x
    "#;
    assert_eq!(run_ok(src), Value::Integer(5));
}

/// 例 5 · 闭包**本地** `LET MUT` + `SET` ⇒ 正常（可变性是本地绑定的自有标志）。
#[test]
fn closure_local_let_mut_set_works() {
    let src = r#"
        LET(f, FUN((), (LET MUT(y, 0); SET(y, 9); y)));
        f()
    "#;
    assert_eq!(run_ok(src), Value::Integer(9));
}

/// 例 6 · 具名递归（**只读**捕获 + caller 回落）不受修复影响。
///
/// 递归调用走 caller-scope fallthrough 读到 `fact` 本身；没有 `SET`，
/// 与可变性无关 ⇒ 必须照常出正确值。
#[test]
fn named_recursion_read_only_capture_still_works() {
    let src = r#"
        LET(fact, FUN((n),
            IF(<=(n, 1),
                1,
                *(n, fact(-(n, 1)))
            )
        ));
        fact(5)
    "#;
    assert_eq!(run_ok(src), Value::Integer(120));
}
