//! [SR-017 修复 2026-11-30] **成员 `FORMAT` 与全局内建 `FORMAT` 的键序一致性契约**。
//!
//! ## 它钉的是什么
//!
//! 标准库册 §4（镜像 4601）：「本成员与全局内建 `FORMAT` 是**同一个函数**……
//! 语义以语言核心册 §10.7 为准」；§2.1（镜像 428）/§18.3.1（镜像 2437）：
//! 字典**键序是插入序**，且「这一点是可观察的」；std.io §1.2（镜像 4320）：
//! 「字典按**插入序**渲染」。
//!
//! 修复前：成员经 `crate::wrap` 进 serde_json（`Map` = BTreeMap，未开
//! `preserve_order`）⇒ 字典键序被改写成**字典序**，与全局内建分叉：
//!
//! | 路径 | `FORMAT("{0}", ["b":1,"a":2])` |
//! |---|---|
//! | 成员 `wlwl:std.format::FORMAT` | `[a: 2, b: 1]` ← 缺陷 |
//! | 全局内建 `FORMAT` | `[b: 1, a: 2]` |
//!
//! ## 已登记的刻意分歧**必须仍然在**
//!
//! §4.1（镜像 4610-4619）只登记了**一条**刻意分歧：`RESULT` 的渲染
//! （成员侧解包 `OK`）。本契约第 3、4 例钉住它**仍然生效** —— 修键序
//! **不得**顺手把这条也统一掉。
//!
//! ## 负向验证
//!
//! 把成员的渲染改回经 `serde_json`（BTreeMap）⇒ 第 1、2 例**必红**。

mod common;

use std::path::PathBuf;
use wlwl_eval::Evaluator;

fn scratch_dir() -> PathBuf {
    common::scratch("wlwl_fmt_key_order")
}

/// 跑一段源，返回末条语句的 `display()`。
fn run(src: &str) -> String {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(scratch_dir());
    match ev.eval(&ast) {
        Ok(v) => v.display(),
        Err(e) => panic!(
            "program must run, got {}: {}",
            e.diagnostic().code.as_str(),
            e.diagnostic().message
        ),
    }
}

/// 例 1 · 成员 `FORMAT` 的字典键序 = **插入序**（与全局内建逐字相同）。
#[test]
fn member_format_renders_dict_keys_in_insertion_order() {
    let member = run(r#"
        IMPORT("wlwl:std.format", ["FORMAT"]);
        FORMAT("{0}", ["b": 1, "a": 2])
    "#);
    let builtin = run(r#"FORMAT("{0}", ["b": 1, "a": 2])"#);
    assert_eq!(
        member, builtin,
        "the member and the global builtin are the same function (§4) — \
         the insertion order must be identical"
    );
    assert_eq!(member, "[b: 1, a: 2]", "insertion order, not lexicographic");
}

/// 例 2 · `FORMAT_NAMED` 同款（它也经同一渲染通道）。
#[test]
fn member_format_named_renders_dict_keys_in_insertion_order() {
    let member = run(r#"
        IMPORT("wlwl:std.format", ["FORMAT_NAMED"]);
        FORMAT_NAMED("{x}", ["x": ["b": 1, "a": 2]])
    "#);
    assert_eq!(member, "[b: 1, a: 2]");
}

/// 例 3 · §4.1 的**已登记差异仍然在**：成员侧对 `RESULT` 解包 `OK`。
///
/// 修键序不改这条 —— 若把两路统一，本例如红。
#[test]
fn member_still_unwraps_ok_while_the_builtin_renders_the_result() {
    let member = run(r#"
        IMPORT("wlwl:std.format", ["FORMAT"]);
        FORMAT("{0}", OK(7))
    "#);
    let builtin = run(r#"FORMAT("{0}", OK(7))"#);
    assert_eq!(
        member, "7",
        "§4.1: the member unwraps OK (registered deliberate divergence)"
    );
    assert_ne!(
        member, builtin,
        "§4.1 divergence must survive the key-order fix"
    );
}

/// 例 4 · 成员侧对**非数据值**（闭包）仍报 `E0030`（既有行为不得放宽）。
#[test]
fn member_still_rejects_a_closure_argument_with_e0030() {
    let src = r#"
        IMPORT("wlwl:std.format", ["FORMAT"]);
        FORMAT("{0}", FUN((x), x))
    "#;
    let ast = wlwl_parser::parse(src, "t.wll").expect("src must parse");
    let mut ev = Evaluator::new().with_base_dir(scratch_dir());
    let err = ev
        .eval(&ast)
        .expect_err("a closure is not JSON-representable — the member must reject it");
    assert_eq!(err.diagnostic().code.as_str(), "E0030");
}

/// 例 5 · 嵌套字典/数组里的键序同样按插入序（回归守卫）。
#[test]
fn nested_containers_also_keep_insertion_order() {
    let member = run(r#"
        IMPORT("wlwl:std.format", ["FORMAT"]);
        FORMAT("{0}", ["z": ["y": 1, "x": 2], "a": 3])
    "#);
    assert_eq!(member, "[z: [y: 1, x: 2], a: 3]");
}
