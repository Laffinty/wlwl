//! [SR-031] `REPEAT` / `PAD_*` 的无界分配 —— 上限契约。
//!
//! ## 缺陷
//!
//! `REPEAT(s, n)` 直接 `s.repeat(n)`、`PAD_*` 直接 `repeat_n(c, n).collect()`
//! ⇒ 超大 `n` 让分配失败走 `handle_alloc_error` ⇒ 进程 **abort**（不是 panic、
//! 没有诊断、退出码无归属）⇒ 语言核心册 §11 的「失败可见」被破坏。
//!
//! 另有一格同族的坑：`REPEAT("", 10^18)` 的结果恒为 `""`，但修复前的实现要
//! **跑 10^18 圈**空串拼接 ⇒ 近乎不返回（那不是 abort，是挂死）。
//!
//! ## 判据
//!
//! - 结果长度**在分配之前**判定：超出 `wlwl_eval::MAX_STRING_BYTES`
//!   ⇒ `E0035`（数值越界）；
//! - `n × len` 的整数溢出 ⇒ `E0035`；
//! - 空串**短路**（O(1)，不是 O(n) 圈）；
//! - 正常规模**不受影响**（既有行为逐字不变）。
//!
//! ## 负向验证
//!
//! 把上限判定去掉（回到缺陷形态）⇒ `REPEAT("ab", 100000000)` 会真的分配
//! 200 MB 并**返回 Ok** ⇒ 「必须报 E0035」那条**必红**（不是 abort，是
//! 断言失败 ⇒ 负向验证本身是安全的）。

use wlwl_eval::{Evaluator, MAX_STRING_BYTES};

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

/// 上限**本身**是一个钉死的常量（口径直接复用 `std.compress` 的
/// `MAX_DECOMPRESSED` —— 不另立第三个数字，D13-021）。
#[test]
fn the_string_length_cap_is_the_shared_byte_array_limit() {
    assert_eq!(
        MAX_STRING_BYTES,
        wlwl_std::compress::MAX_DECOMPRESSED,
        "the cap must be the shared limit (same value, same source)"
    );
    assert_eq!(MAX_STRING_BYTES, 64 * 1024 * 1024);
}

/// 超大重复次数 ⇒ **诊断**，不是 abort。
#[test]
fn a_huge_repeat_count_is_a_diagnostic_not_an_abort() {
    let err = eval(r#"REPEAT("abc", 9223372036854775807);"#)
        .expect_err("a repeat count that overflows the length must fail");
    assert!(
        err.starts_with("E0035"),
        "expected E0035 for an overflowing REPEAT, got: {err}"
    );
}

/// 超出上限（但没溢出整数域）⇒ **诊断**，不是 200 MB 的分配。
#[test]
fn a_repeat_beyond_the_cap_is_a_diagnostic() {
    let err = eval(r#"REPEAT("ab", 100000000);"#).expect_err("a repeat beyond the cap must fail");
    assert!(
        err.starts_with("E0035"),
        "expected E0035 for an over-cap REPEAT, got: {err}"
    );
    assert!(
        err.contains("exceeds"),
        "the diagnostic must say what went over: {err}"
    );
}

/// `PAD_START` / `PAD_END` 同款：目标长度超上限 ⇒ 诊断。
#[test]
fn a_huge_pad_target_is_a_diagnostic() {
    for src in [
        r#"PAD_START("hi", 100000000, "*");"#,
        r#"PAD_END("hi", 100000000, "*");"#,
    ] {
        let err = eval(src).expect_err("a pad target beyond the cap must fail");
        assert!(
            err.starts_with("E0035"),
            "expected E0035 for {src}, got: {err}"
        );
    }
}

/// 极大目标长度的**算术溢出**那格：`n` 本身合法，但字节数算不出来。
#[test]
fn a_pad_target_whose_byte_count_overflows_is_a_diagnostic() {
    let err = eval(r#"PAD_START("hi", 9223372036854775807, "*");"#)
        .expect_err("a pad target that overflows the byte count must fail");
    assert!(
        err.starts_with("E0035"),
        "expected E0035 for an overflowing PAD_START, got: {err}"
    );
}

/// 空串**短路**：结果恒为 `""`，而且**不跑 n 圈**。
///
/// ⚠ 这一条**不是**判别性用例（缺陷形态下结果也是 `""`）—— 它守的是
/// **不挂死**：缺陷形态要跑 10^6 圈（10^18 圈就是挂死）。判别性由上面三条
/// 承担。
#[test]
fn an_empty_string_repeat_is_short_circuited() {
    let v = eval(r#"REPEAT("", 1000000);"#).expect("an empty repeat must succeed");
    assert_eq!(v, "", "the result must be the empty string, got {v}");
}

/// 正常规模**逐字不变**（回归守卫）。
#[test]
fn ordinary_repeats_and_pads_are_untouched() {
    assert_eq!(eval(r#"REPEAT("ab", 3);"#).unwrap(), "ababab");
    assert_eq!(eval(r#"REPEAT("x", 0);"#).unwrap(), "");
    assert_eq!(eval(r#"PAD_START("hi", 5, "*");"#).unwrap(), "***hi");
    assert_eq!(eval(r#"PAD_END("hi", 5, "*");"#).unwrap(), "hi***");
    // 负数仍是「不报错、不改动」（既有口径）。
    assert_eq!(eval(r#"PAD_START("hi", -3, "*");"#).unwrap(), "hi");
    // 负重复次数仍是 E0030（类型错），不得被本次改动放松。
    let err = eval(r#"REPEAT("ab", -1);"#).expect_err("a negative count is still E0030");
    assert!(
        err.starts_with("E0030"),
        "expected E0030 for a negative REPEAT count, got: {err}"
    );
}
