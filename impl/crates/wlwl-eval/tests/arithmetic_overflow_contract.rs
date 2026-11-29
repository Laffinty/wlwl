//! [SR-002 修复 2026-11-30] **整数除法/取模溢出契约**:`/` 与 `%` 的
//! `i64::MIN ÷ -1` 必须报 `E0035`,不许裸 panic。
//!
//! ## 它钉的是什么
//!
//! 语言册 §2.2(溢出失败必须可见,同族走 `E0035`)+ §11 的失败可见纪律:
//! `+` / `-` / `*` / `NEG` 都有 checked 判定报 `E0035`,唯 `/`、`%` 此前
//! 只挡除零、随后直接 `i1 / i2` / `i1 % i2` ⇒ Rust 的
//! `i64::MIN / -1` 与 `i64::MIN % -1` 是**整数溢出 panic**(debug/release
//! 均崩)。本契约表钉住修复后的五个面:
//!
//! 1. `/(i64::MIN, -1)` 与 `%(i64::MIN, -1)` ⇒ **`E0035`**(第 1、2 例)
//!    —— 与 `+` / `-` / `*` 的 checked 分支同族(消息文案由实现与
//!    `integer overflow in `op`: a op b exceeds i64 range` 家族逐字对齐,
//!    **本契约只断码、不断消息全文**,避免跟文案耦合);
//! 2. 截断语义基线**逐字不动**(第 3~5 例):`/(-7, 2) = -3`、
//!    `/(-7, -2) = 3`(§9.5 row 1,向零截断)、`%(-7, 2) = -1`
//!    (row 2,符号随被除数);
//! 3. 除零口径**不动**(第 6、7 例):`/` 与 `%` 对零除数仍 `E1003`;
//! 4. 取值通道自证(第 8 例):`INT(-9223372036854775808.0)` 精确返回
//!    `i64::MIN` —— 第 1、2 例的被除数正是从这里来的
//!    (⚠ `-9223372036854775808` **写不成整型字面量**,词法层会报
//!    `E0001`;浮点形态 `.0` 才合法,见 `failure_surface_contract.rs`);
//! 5. 同族一致性(第 9 例):`+(i64::MAX, 1)` 仍 `E0035`
//!    (`tests/` 此前没有 `+` 溢出契约,此例把「族」钉全)。
//!
//! ## 负向验证
//!
//! 把 `builtin_div` / `builtin_mod` 里的 `if *i1 == i64::MIN && *i2 == -1`
//! 守卫删掉 ⇒ 第 1、2 例**必红**:库内是裸溢出 panic(测试线程 panic 于
//! `lib.rs:7226` / `lib.rs:7267`,`eval` 不接 panic ⇒ `err_code_of` 走不到
//! 断言);CLI 层才经 `catch_unwind` 包成 `E0100`(internal error)。
//! **缺陷形态实测读数**(HEAD = 6017344 源码经 `git archive` 导出后独立
//! 构建 + 2026-11-30 00:40 预构建 `impl/target/debug/wlwl.exe`(该二进制
//! SR-002 未修,读数相同)):
//!
//! * `/(INT(-9223372036854775808.0), -1)` ⇒
//!   `internal error at crates\wlwl-eval\src\lib.rs:7226:50: attempt to
//!   divide with overflow` + `error[E0100]`,**exit 101**、零 `E0035` 诊断;
//! * `%(INT(-9223372036854775808.0), -1)` ⇒ 同型,`lib.rs:7267:43:
//!   attempt to calculate the remainder with overflow`,**exit 101**;
//! * 基线三条在同一构建上全对(`-9223372036854775808` / `-3` / `3` / `-1`,
//!   exit 0)⇒ 第 3~8 例是**回归守卫**,修复不得碰它们。
//!
//! 复原后本文件逐字节一致。

mod common;

use std::path::PathBuf;
use wlwl_eval::Evaluator;
use wlwl_value::Value;

fn scratch_dir() -> PathBuf {
    common::scratch("wlwl_arith_overflow")
}

/// 跑程序,失败即 panic(供期望成功的用例)。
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

/// 跑程序,取失败诊断的码(供期望 E0035 / E1003 的用例)。
fn err_code_of(src: &str) -> String {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(scratch_dir());
    let err = ev
        .eval(&ast)
        .expect_err("program must fail (this contract pins the failure)");
    err.diagnostic().code.as_str().to_string()
}

/// `i64::MIN` 的唯一合法源码形态:浮点字面量的幅值不受 `i64` 词法上限约束,
/// `INT` 截断回零方向恰好落在 `i64::MIN`。
const INT_MIN: &str = "INT(-9223372036854775808.0)";

/// 例 1 · [SR-002 本体] `/(i64::MIN, -1)` ⇒ **E0035**(整数溢出族)。
///
/// 修复前:Rust `i64::MIN / -1` 溢出 panic ⇒ `catch_unwind` 包成
/// `E0100` internal error、CLI exit 101、零诊断。
#[test]
fn div_i64_min_by_minus_one_is_e0035() {
    let src = format!("/({INT_MIN}, -1)");
    assert_eq!(err_code_of(&src), "E0035");
}

/// 例 2 · [SR-002 本体] `%(i64::MIN, -1)` ⇒ **E0035**(与 `/` 同型同族)。
///
/// 修复前:`i64::MIN % -1` 溢出 panic ⇒ 同上 `E0100`、exit 101。
#[test]
fn mod_i64_min_by_minus_one_is_e0035() {
    let src = format!("%({INT_MIN}, -1)");
    assert_eq!(err_code_of(&src), "E0035");
}

/// 例 3 · 截断基线:`/(-7, 2) = -3`(§9.5 row 1,向零截断)。
///
/// 溢出守卫**不得**改变普通除法的截断语义。
#[test]
fn div_truncates_toward_zero() {
    assert_eq!(run_ok("/(-7, 2)"), Value::Integer(-3));
}

/// 例 4 · 截断基线:`/(-7, -2) = 3`(双负得正,仍向零截断)。
#[test]
fn div_negative_divisor_sign_cancels() {
    assert_eq!(run_ok("/(-7, -2)"), Value::Integer(3));
}

/// 例 5 · 截断基线:`%(-7, 2) = -1`(§9.5 row 2,符号随被除数)。
#[test]
fn mod_sign_follows_dividend() {
    assert_eq!(run_ok("%(-7, 2)"), Value::Integer(-1));
}

/// 例 6 · 除零口径不动:`/` 对零除数仍 **E1003**。
///
/// 溢出守卫必须排在除零守卫**之后**(或至少不得抢掉除零的报错权)。
#[test]
fn div_by_zero_is_still_e1003() {
    assert_eq!(err_code_of("/(-7, 0)"), "E1003");
}

/// 例 7 · 除零口径不动:`%` 对零除数仍 **E1003**("modulo by zero")。
#[test]
fn mod_by_zero_is_still_e1003() {
    assert_eq!(err_code_of("%(-7, 0)"), "E1003");
}

/// 例 8 · 取值通道自证:`INT(-9223372036854775808.0)` 精确 == `i64::MIN`。
///
/// 这条保证第 1、2 例的被除数**确实是** `i64::MIN`(而不是某个近似浮点),
/// 让溢出守卫的触发条件无歧义。
#[test]
fn int_of_float_min_roundtrips_to_i64_min() {
    assert_eq!(run_ok(INT_MIN), Value::Integer(i64::MIN));
}

/// 例 9 · 同族一致性:`+(i64::MAX, 1)` 仍 **E0035**。
///
/// `+` / `-` / `*` 的 checked 分支是 SR-002 修复的**对齐基准**;`tests/`
/// 此前没有 `+` 溢出契约(failure_surface / str_math 只用 `-(0, MAX)` 构造
/// `i64::MIN`),此例把「族」在契约层钉全 —— 修复不得顺手动它。
#[test]
fn add_overflow_is_still_e0035_family() {
    assert_eq!(err_code_of("+(9223372036854775807, 1)"), "E0035");
}
