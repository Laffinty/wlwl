//! [SR-030] `INT` 对**恰为 2^63** 的 FLOAT 差一漏判 —— 边界契约。
//!
//! 规范基线：`docs/wlwl-spec-reference.md`（v1.0.4 合并镜像）语言核心册
//! **§2.2**（溢出必须失败可见）与 **§9.5 row 7**（`INT` 的 FLOAT 转换：
//! 向零截断；**越界 ⇒ E0035**）。
//!
//! ## 缺陷
//!
//! `builtin_int` 的越界判据写的是 `*f > (i64::MAX as f64)`。而
//! **`i64::MAX as f64` 精确等于 2^63**（f64 装不下 `i64::MAX` 本身）⇒
//! 那个**恰好等于上界**的值被判「在范围内」⇒ 落到 `*f as i64` ⇒ Rust 的
//! `as` 是**饱和**转换（不是回绕）⇒ **静默得到 `i64::MAX`**（= 9223372036854775807）
//! ⇒ **静默丢精度**，且没有 E0035。
//!
//! ## 修法
//!
//! 上界改成 `>=`（`2^63` 报 E0035）；**下界不动**（`i64::MIN as f64` 精确等于
//! `-2^63`，而 `-2^63` **是合法的 i64** ⇒ 必须用 `<` 才不会误拒它）。
//!
//! ## 负向验证
//!
//! 把 `>=` 改回 `>` ⇒ `a_float_of_exactly_2_pow_63_must_be_rejected` **必红**
//! （它会静默得到 `i64::MAX`）；其余三条边界用例**保持绿**。

use wlwl_eval::{Evaluator, Value};

/// 跑一段 WLWL 源码 ⇒ `Ok(值的 display())` 或 `Err(首条诊断的「码 消息」)`。
fn eval(src: &str) -> Result<String, String> {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new();
    match ev.eval(&ast) {
        Ok(v) => Ok(v.display()),
        Err(e) => {
            let d = e
                .diagnostics()
                .first()
                .cloned()
                .unwrap_or_else(|| panic!("expected a diagnostic, got none: {src}"));
            if d.message.is_empty() {
                Err(d.code.as_str().to_string())
            } else {
                Err(format!("{} {}", d.code.as_str(), d.message))
            }
        }
    }
}

/// **判别性用例**：`2^63` 这个值**恰好等于**上界 ⇒ 必须报 **E0035**，
/// 而不是静默饱和成 `i64::MAX`（修复前的形态）。
#[test]
fn a_float_of_exactly_2_pow_63_must_be_rejected() {
    let err = eval("INT(9223372036854775808.0)").expect_err("2^63 must be out of range");
    assert!(
        err.starts_with("E0035"),
        "expected E0035 for INT(2^63), got: {err}"
    );
    // 修复前的形态：静默饱和成 i64::MAX（= 2^63 − 1）⇒ 少了一格。
    assert_ne!(
        err, "9223372036854775807",
        "the defect form silently saturated instead of reporting E0035"
    );
}

/// `-2^63` **是合法的 i64**（`i64::MIN`）⇒ 绝不能误拒。
#[test]
fn a_float_of_exactly_neg_2_pow_63_must_still_be_accepted() {
    let v = eval("INT(-9223372036854775808.0)").expect("−2^63 is a valid i64");
    assert_eq!(v, "-9223372036854775808", "got {v}");
}

/// `2^63` **之下**最大的那个 f64（`2^63 − 1024`）⇒ 仍在 i64 范围内 ⇒ 必须接受，
/// 且**不能**被新的 `>=` 误拒。
#[test]
fn the_largest_f64_below_2_pow_63_must_still_be_accepted() {
    let v = eval("INT(9223372036854774784.0)").expect("2^63 − 1024 fits in i64");
    assert_eq!(v, "9223372036854774784", "got {v}");
}

/// 越界的另一侧与无穷大：**仍**报 E0035（不得被本次改动放松）。
#[test]
fn out_of_range_floats_keep_reporting_e0035() {
    for src in [
        "INT(1e999)",                  // +Inf
        "INT(-1e999)",                 // −Inf
        "INT(18446744073709551616.0)", // 2^64
    ] {
        let err = eval(src).expect_err("out-of-range float must be rejected");
        assert!(err.starts_with("E0035"), "{src} expected E0035, got: {err}");
    }
}

/// 向零截断的既有语义**不变**（§9.5 row 7）。
#[test]
fn int_truncates_toward_zero_as_before() {
    assert_eq!(eval("INT(1.9)").expect("1.9 truncates"), "1");
    assert_eq!(eval("INT(-1.9)").expect("-1.9 truncates"), "-1");
    assert_eq!(eval("INT(0.0)").expect("0.0"), "0");
}

/// `INT` 的非 FLOAT 分支**不受影响**（INTEGER / STRING / 类型错）。
#[test]
fn int_on_other_types_is_unchanged() {
    assert_eq!(eval("INT(42)").expect("INTEGER passthrough"), "42");
    assert_eq!(eval("INT(\"42\")").expect("STRING parse"), "42");
    let err = eval("INT(TRUE)").expect_err("BOOLEAN is a type error");
    assert!(err.starts_with("E0030"), "expected E0030, got: {err}");
    // 编译器/求值器的 `Value` 构造仍需被用到（保持 import 有意义）。
    assert!(matches!(Value::Integer(1), Value::Integer(1)));
}
