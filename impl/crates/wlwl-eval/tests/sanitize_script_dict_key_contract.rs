//! [SR-019 修复 2026-11-30] **`HTML_SANITIZE_SCRIPT` 的字典键口径契约**。
//!
//! ## 它钉的是什么
//!
//! 标准库册 §13.4（镜像 5786）逐字：「**失败口径:全函数,且不因内容失败。**
//! ……任何输入都**无法**终止 script data 状态 ⇒ **没有任何值能让它出错**。」
//! 而 §13.1 成员表（镜像 5706）/ §13 共享失败口径（镜像 5717）把原生诊断
//! **限定**在「实参类型错 E0030 / 元数错 E0022 / policy 形态错 E0030」。
//!
//! 语言层 §2.1（镜像 429）：字典的键**必须**是 `STRING`、`INTEGER` 或
//! `INSTANCE` ⇒ **整数键字典是合法值**（`dict_key_type_gate` 放行三型）。
//!
//! 修复前：成员把实参交给共享的 `crate::json::value_to_json`，该函数对字典键
//! 写死 `STRING` ⇒ 含整数键的**合法值**得到
//! `E0030: std argument: expected string dict key, got integer` ⇒
//! 违反「没有任何值能让它出错」。
//!
//! 修复后：成员**本地**把非 STRING 键规范化为 JSON 对象键（INTEGER ⇒ 十进制
//! 文本；INSTANCE ⇒ 稳定的实例文本），输出合法 JSON 且**不报错**。
//! ⚠ `crate::json::value_to_json` 的共享语义**未动**（`std.json::STRINGIFY`
//! 对整数键仍报 E0030 —— 那是**待裁决项**，不在本契约范围）。
//!
//! ## 负向验证
//!
//! 去掉 `json_key_normalized`（让成员直接 `value_to_json`）⇒ 例 1、2 **必红**。

mod common;

use std::path::PathBuf;
use wlwl_eval::Evaluator;

fn scratch_dir() -> PathBuf {
    common::scratch("wlwl_san_key")
}

fn run(src: &str) -> String {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(scratch_dir());
    match ev.eval(&ast) {
        Ok(v) => v.display(),
        Err(e) => panic!(
            "§13.4 says no value may make this member fail, got {}: {}",
            e.diagnostic().code.as_str(),
            e.diagnostic().message
        ),
    }
}

/// 例 1 · 含 **INTEGER 键**的字典：不报错，输出合法的 `<script>` 块，
/// 键是**十进制文本**。
#[test]
fn integer_key_becomes_decimal_text_and_never_fails() {
    let out = run(r#"
        IMPORT("wlwl:std.sanitize", ["HTML_SANITIZE_SCRIPT"]);
        HTML_SANITIZE_SCRIPT(INDEX_SET(["a": 0], 1, "x"))
    "#);
    assert!(
        out.starts_with(r#"<script type="application/json">"#),
        "must stay a script block, got {out}"
    );
    assert!(
        out.contains(r#""1":"x""#),
        "the integer key 1 must be serialised as decimal text, got {out}"
    );
    assert!(
        out.contains(r#""a":0"#),
        "the string key must be untouched, got {out}"
    );
}

/// 例 2 · 含 **INSTANCE 键**的字典：同样不报错，且输出**确定**
/// （同一输入跑两次逐字相同 —— 不得含内存地址）。
#[test]
fn instance_key_is_deterministic_and_never_fails() {
    let src = r#"
        IMPORT("wlwl:std.sanitize", ["HTML_SANITIZE_SCRIPT"]);
        LET(C, CLASS("C", NULL, []));
        HTML_SANITIZE_SCRIPT(INDEX_SET(["a": 0], NEW(C), 1))
    "#;
    let first = run(src);
    let second = run(src);
    assert_eq!(
        first, second,
        "the instance key must serialise deterministically (no addresses)"
    );
    assert!(
        first.starts_with(r#"<script type="application/json">"#),
        "must stay a script block, got {first}"
    );
}

/// 例 3 · 字符串键的既有行为**一字不变**（回归守卫）。
#[test]
fn string_keys_are_unchanged() {
    let out = run(r#"
        IMPORT("wlwl:std.sanitize", ["HTML_SANITIZE_SCRIPT"]);
        HTML_SANITIZE_SCRIPT(["a": 1])
    "#);
    assert_eq!(out, r#"<script type="application/json">{"a":1}</script>"#);
}

/// 例 4 · 规范化**不丢键、且输出确定**（同一输入两次逐字节相同）。
///
/// ⚠ §13 不承诺本成员输出的**键序**（JSON 对象按本仓 `serde_json::Map`
/// 的既有口径渲染；`STRINGIFY` 同款），故本契约**不**钉插入序 —— 它钉的是
/// 「规范化前后键集合不变 + 输出确定」这两件可观察事实。
#[test]
fn normalization_keeps_every_key_and_is_deterministic() {
    let src = r#"
        IMPORT("wlwl:std.sanitize", ["HTML_SANITIZE_SCRIPT"]);
        HTML_SANITIZE_SCRIPT(["z": 1, "a": 2])
    "#;
    let first = run(src);
    let second = run(src);
    assert_eq!(first, second, "the output must be deterministic");
    assert!(
        first.contains(r#""z":1"#) && first.contains(r#""a":2"#),
        "every key must survive the normalisation, got {first}"
    );
}
