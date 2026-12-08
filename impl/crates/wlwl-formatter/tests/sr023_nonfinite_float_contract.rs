//! [SR-023] 非有限浮点的**可再解析**形态 —— 格式化器契约。
//!
//! ## 缺陷
//!
//! `render_float` 对 `±inf` 输出 `inf` / `inf.0`（Rust 的 `{}` 给出 `inf`，
//! 而 `inf` 里既没有 `.` 也没有 `e` ⇒ 被补成 `inf.0`）⇒ `wlwl fmt` 会把源
//! 文件里的 `1e999` 改写成**再也解析不了**的文本（`inf` 被词法层读成标识符
//! ⇒ `E0020`）⇒ **`wlwl fmt` 把能跑的程序改成了不能跑的**。
//!
//! ## 判据
//!
//! - 格式化输出**能被解析器读回**；
//! - 读回的值**恒等于**原来的 `+inf`（不是别的浮点）；
//! - 格式化**幂等**（`fmt(fmt(x)) == fmt(x)`）；
//! - 输出里**不含**裸的 `inf` 标识符（那不可解析）。
//!
//! ## 负向验证
//!
//! 把 `wlwl_ast::source::render_float` 改回缺陷形态（`inf` / `inf.0`）⇒ 输出
//! 不可再解析 ⇒ 「必须能读回」与「不含裸 inf」两条**必红**。

use wlwl_ast::{Expr, Literal};
use wlwl_formatter::format;
use wlwl_parser::parse;

fn fmt_src(src: &str) -> String {
    format(&parse(src, "t.wll").expect("parse failed"))
}

/// 从 AST 里取出**第一个**浮点字面量。
fn first_float(e: &Expr) -> Option<f64> {
    match e {
        Expr::Literal(Literal::Float(f), _) => Some(*f),
        Expr::Block { exprs, .. } => exprs.iter().find_map(first_float),
        Expr::Let { value, .. } => first_float(value),
        // ⚠ 前导符号字面量在语法分析阶段被改写成 `-(0, x)`（语言核心册
        // §1.6 的实现注）⇒ 负数的浮点字面量藏在**调用**里。
        Expr::Call { args, .. } => args.iter().find_map(first_float),
        _ => None,
    }
}

#[test]
fn an_infinite_literal_round_trips_through_the_formatter() {
    let src = "LET(x, 1e999);";
    let out = fmt_src(src);
    assert!(
        !out.contains("inf"),
        "the formatter must not emit a bare `inf` (it does not re-parse): {out}"
    );
    let ast = parse(&out, "t.wll")
        .unwrap_or_else(|e| panic!("the formatter output must re-parse: {out}\n{e}"));
    let f = first_float(&ast).expect("the float literal must survive the round trip");
    assert!(
        f.is_infinite() && f.is_sign_positive(),
        "the value must stay +inf, got {f}"
    );
    assert_eq!(out, fmt_src(&out), "the formatter must be idempotent");
}

#[test]
fn a_negative_infinite_literal_has_a_re_readable_form() {
    // `-1e999` 在语法层是「一元负号作用于 `1e999`」⇒ AST 里是**正**的 inf
    // 字面量包在调用里 ⇒ 格式化后仍要读回同一个值。
    let src = "LET(x, -1e999);";
    let out = fmt_src(src);
    assert!(
        !out.contains("inf"),
        "the formatter must not emit a bare `inf` (it does not re-parse): {out}"
    );
    let ast = parse(&out, "t.wll")
        .unwrap_or_else(|e| panic!("the formatter output must re-parse: {out}\n{e}"));
    let f = first_float(&ast).expect("the float literal must survive the round trip");
    assert!(
        f.is_infinite() && f.is_sign_positive(),
        "the operand must stay +inf, got {f}"
    );
    assert_eq!(out, fmt_src(&out), "the formatter must be idempotent");
}

#[test]
fn a_finite_float_is_untouched() {
    // 回归守卫：有限浮点的渲染**逐字节不变**（本次只动了非有限那一格）。
    // ⚠ 规范形式里**块的最后一条语句不带分号**（§16.3 rule 3）。
    assert_eq!(fmt_src("LET(x, 1.5);"), "LET(x, 1.5)\n");
    assert_eq!(fmt_src("LET(x, 2.0);"), "LET(x, 2.0)\n");
}
