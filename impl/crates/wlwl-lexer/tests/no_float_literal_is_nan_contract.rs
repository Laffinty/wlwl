//! [SR-023 / SR-028] 词法层的**不变量**：浮点字面量**产不出 `NaN`**。
//!
//! ## 它钉的是什么
//!
//! `wlwl_ast::source::render_float` 对 `NaN` 返回 `None`（`NaN` **没有**源码
//! 形态），而 `wlwl-formatter` 的 `render_literal` 对这种情况是 `expect`
//! （内部不变量被破坏 ⇒ 显式 panic，**不**静默产出非法源码）。
//!
//! 这条不变量**依赖词法层**：Rust 的 `f64` 解析只会给出**有限值**或 `±inf`
//! （溢出给 `inf`，不报错）⇒ 词法层产不出 `NaN` ⇒ 那个 `expect` 只可能
//! 被**程序化构造的 AST** 触发。
//!
//! ⚠ 若哪天词法层改了（比如把某个字面量形态映射成 `NaN`），格式化器的
//! `expect` 就会在真实程序上炸 ⇒ 本文件就是那条**提前报警**。
//!
//! ## 负向验证
//!
//! 把词法层的浮点解析改成能产出 `NaN`（例如把解析结果换成 `f64::NAN`）⇒
//! 例 1 **必红**。

use wlwl_lexer::{lex, TokenKind};

fn floats(src: &str) -> Vec<f64> {
    lex(src, "t.wll")
        .unwrap_or_else(|e| panic!("the fixture must lex: {src}\n{e}"))
        .iter()
        .filter_map(|t| match t.kind {
            TokenKind::Float(f) => Some(f),
            _ => None,
        })
        .collect()
}

#[test]
fn no_float_literal_yields_nan() {
    for src in [
        "1.0", "0.5", "2.5e-3", "1e308", "1E+308", "1e309", "1e999", "-1e999",
    ] {
        for f in floats(src) {
            assert!(
                !f.is_nan(),
                "a float literal must never be NaN: {src} -> {f}"
            );
        }
    }
}

#[test]
fn an_overflowing_float_literal_is_infinity_not_nan() {
    // 这条同时钉住 SR-023 依赖的那条 Rust 语义：**溢出给 `inf`，不报错**
    // （若哪天 Rust 改成报错，`1e309` 就不再是 `+inf` ⇒ 格式化器的无穷写法
    // 会失效 ⇒ 那条契约会先红）。
    let fs = floats("1e999");
    assert_eq!(
        fs.len(),
        1,
        "the fixture must produce exactly one float token"
    );
    assert!(
        fs[0].is_infinite() && fs[0].is_sign_positive(),
        "an overflowing literal must be +inf, got {}",
        fs[0]
    );
}
