//! 字面量的**源码形态**渲染（SR-028 / SR-023）。
//!
//! ## 为什么这份代码住在 `wlwl-ast`
//!
//! 此前「把字面量渲染成文本」有**两份**互不一致的实现：
//!
//! - `wlwl-formatter` 的 `render_literal` / `quote` / `render_float`
//!   —— 规范形式（语言核心册 §16.3），供 `wlwl fmt` 用；
//! - `wlwl-ast` 的 `impl Display for Literal`
//!   —— **不是**规范形式，却**长得像**源码。
//!
//! 后者渲染出的文本**不可再解析**（字符串不转义、插值走 Rust 的 `{:#?}`）
//! ⇒ 消费方容易把它当源码用（**SR-028**）；而前者的 `render_float` 对非有限
//! 浮点输出 `inf.0` ⇒ `wlwl fmt` 会把 `1e999` 改写成**再也解析不了**的文本
//! （**SR-023**）。
//!
//! ⇒ 源码形态的渲染**只有一份**，放在 `wlwl-ast`（`wlwl-formatter` 依赖它；
//! 反过来会让 `wlwl-ast` 依赖 `wlwl-formatter` ⇒ 成环）⇒ 两侧共用。
//!
//! ## 三条不变量
//!
//! 1. **可再解析**：[`literal_to_source`] 返回的文本一定能被解析器读回成
//!    **同一个值**（⚠ **同一个节点**只在非负数上成立：语言核心册 §1.6 的
//!    实现注写明前导符号字面量 `-x` 在语法分析阶段被改写成 `-(0, x)`
//!    ⇒ 负数的源码形态读回来是**一元减号调用**，值相同、节点不同）。
//! 2. **`Interpolated` 没有源码形态**：`${…}` 里是完整表达式，要渲染成源码
//!    需要一整套表达式打印器（那是 `wlwl-formatter` 的活）⇒ 返回 `None`。
//! 3. **`NaN` 没有源码形态**：词法层产不出 `NaN`（Rust 的 `f64` 解析只会
//!    给出有限值或 `±inf`）⇒ 返回 `None`。这条由
//!    `wlwl-lexer` 的 `no_float_literal_is_nan` 契约钉住。

use crate::Literal;

/// 把字符串渲染成 `"…"` 形态的**字面量**。
///
/// 转义集与词法层**逐字一致**（语言核心册 §1.8：`\n` `\t` `\r` `\\` `\"`
/// `\$` `\0`）⇒ 引用是词法的**精确逆**。
///
/// ⚠ **`$` 必须转义**（§1.8）：不转义的话，值 `a${b}` 会被渲染成源码
/// `"a${b}"` —— 重新解析时它变成**对 `b` 的插值** ⇒ 程序含义被改变
/// （而 `\$` 甚至会在运行期变成 `E0020`：未定义名字）。
pub fn quote_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// 浮点的源码形态。`None` = 该值**没有**源码形态（只有 `NaN`）。
///
/// ## 有限值
///
/// Rust 的 `{}` 已经能往返有效数字；这里只保证**小数点或指数**在场
/// （`1.0` 绝不能渲染成 `1` —— 词法层会把 `1` 读回 `INTEGER`）。
///
/// ## `±inf`
///
/// **SR-023**：修复前这里输出 `inf` / `inf.0` ⇒ `wlwl fmt` 会把源文件里的
/// `1e999` 改写成 `inf.0` —— 那段文本**再也解析不了**（`inf` 会被读成标识符
/// ⇒ `E0020`）⇒ `wlwl fmt` **把能跑的程序改成了不能跑的**。
///
/// 现在改用**同值的字面量**：`1e309`（双精度溢出成 `inf` 的**最小**指数 ——
/// `1e308` 仍是有限值）⇒ 渲染结果**能被解析器读回成同一个 `+inf`**，
/// 格式化器因此仍然是幂等的、且不改变程序含义。
///
/// ⚠ Rust 的 `f64` 解析在溢出时给 `inf`（不报错）—— 这条行为由
/// `wlwl-ast` 的 `sr028_023_source_contract` 钉住（Rust 若改语义，那条契约
/// 会先红）。
pub fn render_float(f: f64) -> Option<String> {
    if f.is_nan() {
        // `NaN` 没有源码形态（见模块头的第三条不变量）。
        return None;
    }
    if f.is_infinite() {
        return Some(if f.is_sign_negative() {
            "-1e309".to_string()
        } else {
            "1e309".to_string()
        });
    }
    let s = format!("{}", f);
    if s.contains('.') || s.contains('e') || s.contains('E') {
        Some(s)
    } else {
        Some(format!("{}.0", s))
    }
}

/// 字面量的源码形态。`None` = 该字面量**没有**源码形态
/// （`Interpolated` 与 `NaN`）。
///
/// 见模块头的三条不变量。
pub fn literal_to_source(lit: &Literal) -> Option<String> {
    match lit {
        Literal::Integer(v) => Some(v.to_string()),
        Literal::Float(f) => render_float(*f),
        Literal::String(s) => Some(quote_string(s)),
        Literal::Boolean(true) => Some("TRUE".to_string()),
        Literal::Boolean(false) => Some("FALSE".to_string()),
        Literal::Null => Some("NULL".to_string()),
        // 插值字符串的源码形态需要**表达式打印器**（`${…}` 里是完整表达式）
        // ⇒ 本模块给不出 ⇒ `None`。要规范形式请走 `wlwl-formatter`。
        Literal::Interpolated(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finite_float_keeps_its_fraction() {
        assert_eq!(render_float(1.0).as_deref(), Some("1.0"));
        assert_eq!(render_float(1.5).as_deref(), Some("1.5"));
        assert_eq!(render_float(-2.0).as_deref(), Some("-2.0"));
    }

    #[test]
    fn infinity_has_a_source_form_but_nan_does_not() {
        assert_eq!(render_float(f64::INFINITY).as_deref(), Some("1e309"));
        assert_eq!(render_float(f64::NEG_INFINITY).as_deref(), Some("-1e309"));
        assert_eq!(render_float(f64::NAN), None);
    }

    #[test]
    fn the_infinity_form_reads_back_as_the_same_value() {
        // 「1e309」必须是 `+inf`（Rust 的解析在溢出时给 inf）⇒ 否则
        // 渲染结果不可再解析，SR-023 的修复就落空了。
        assert_eq!("1e309".parse::<f64>().unwrap(), f64::INFINITY);
        assert_eq!("-1e309".parse::<f64>().unwrap(), f64::NEG_INFINITY);
    }

    #[test]
    fn a_dollar_sign_is_escaped() {
        // 不转义 `$` ⇒ 值 `a${b}` 渲染成 `"a${b}"` ⇒ 重新解析变成对 `b`
        // 的插值 ⇒ 含义被改变。
        assert_eq!(quote_string("a${b}"), "\"a\\${b}\"");
    }

    #[test]
    fn an_interpolated_literal_has_no_source_form() {
        assert_eq!(
            literal_to_source(&Literal::Interpolated(vec![crate::StrPart::Text(
                "x".into()
            )])),
            None
        );
    }
}
