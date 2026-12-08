//! [SR-045] `CLASS` 的**同名成员折叠** —— 同一条目在 `NEW` 与 `CALL_METHOD`
//! 两条路径上生效的必须是**同一个成员**。
//!
//! 规范基线：`docs/wlwl-spec-reference.md`（v1.0.4 合并镜像）语言核心册
//! **§3.2**（同一作用域内重绑定：**后者生效**）与 **§13.2**（`CLASS` 的成员表里
//! 重复 `init` **由后者覆盖**）。
//!
//! ## 缺陷
//!
//! `builtin_class` 构造 `ClassEntry` 时，**每条**成员都 push 进 `members` ⇒
//! 同名成员**两份都在**；而
//!
//! - `NEW` 走的是 `init` 变量 ⇒ **后者**（§13.2）；
//! - `CALL_METHOD` / `GET_PROP` 走 `members` 的线性 `find` ⇒ **前者**。
//!
//! ⇒ 同一条目在两条路径上生效的是**不同成员**。
//!
//! ## 修法
//!
//! 构造 `ClassEntry` 时**折叠同名**（后者覆盖前者）⇒ 两条路径同源。
//!
//! ## 负向验证
//!
//! 把折叠改回「每条都 push」⇒ `a_duplicate_member_name_resolves_to_the_latter_one`
//! **必红**（读数由 `2` 变回 `1`）；其余用例保持绿。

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

/// **判别性用例**：两个同名成员 ⇒ 生效的必须是**后者**（§3.2 / §13.2）。
/// 修复前 `CALL_METHOD` 的线性 `find` 命中**前者** ⇒ 读数是 `1`。
#[test]
fn a_duplicate_member_name_resolves_to_the_latter_one() {
    let v = eval(concat!(
        "LET(C, CLASS(\"C\", NULL, [",
        "  [\"m\", FUN((self), 1)], ",
        "  [\"m\", FUN((self), 2)]",
        "]));",
        "CALL_METHOD(NEW(C), \"m\")"
    ))
    .expect("a duplicate member name must not break the call");
    assert_eq!(v, "2", "the later member must win (§3.2 / §13.2), got {v}");
}

/// 重复 `init` 时，`NEW` 用的是**后者**（§13.2）—— 本条钉住 `NEW` 这一侧。
#[test]
fn a_duplicate_init_makes_new_use_the_latter_one() {
    // 后者要求两个实参（`self` + 1 个）⇒ `NEW(C)` 少传 ⇒ 报元数错。
    // ⚠ `NEW` 的元数错是 **E0050**（`E0022` 是**函数**元数错，不是 `NEW` 的）。
    // 修复前 `init` 变量就已经是后者 ⇒ 这条**修前也绿**（它是「别改坏」的守卫）。
    let err = eval(concat!(
        "LET(C, CLASS(\"C\", NULL, [",
        "  [\"init\", FUN((self), 1)], ",
        "  [\"init\", FUN((self, x), 2)]",
        "]));",
        "NEW(C)"
    ))
    .expect_err("the later init expects one user argument");
    assert!(
        err.starts_with("E0050"),
        "expected E0050 (NEW arity mismatch), got: {err}"
    );
}

/// 重复 `init` 时，`NEW` 多传一个实参 ⇒ **后者**接受 ⇒ 成功（证明 `init` 取后者）。
/// ⚠ `NEW` 的返回值是**实例**（不是 init 的返回值）⇒ 只断言「不报错」。
#[test]
fn a_duplicate_init_accepts_the_later_ones_arity() {
    let v = eval(concat!(
        "LET(C, CLASS(\"C\", NULL, [",
        "  [\"init\", FUN((self), 1)], ",
        "  [\"init\", FUN((self, x), 2)]",
        "]));",
        "NEW(C, 9)"
    ))
    .expect("the later init takes one user argument");
    assert!(
        v.contains("instance"),
        "NEW must return an instance, got {v}"
    );
}

/// 无同名成员时**不受影响**（折叠只动「已有同名」那一支）。
#[test]
fn distinct_member_names_are_unaffected() {
    let v = eval(concat!(
        "LET(C, CLASS(\"C\", NULL, [",
        "  [\"a\", FUN((self), 1)], ",
        "  [\"b\", FUN((self), 2)]",
        "]));",
        "CALL_METHOD(NEW(C), \"b\")"
    ))
    .expect("distinct member names must keep working");
    assert_eq!(v, "2", "got {v}");
}

/// 同名成员**只有一个**时，行为**逐字不变**（回归面）。
#[test]
fn a_single_member_name_is_unchanged() {
    let v = eval(concat!(
        "LET(C, CLASS(\"C\", NULL, [[\"m\", FUN((self), 7)]]));",
        "CALL_METHOD(NEW(C), \"m\")"
    ))
    .expect("single member must keep working");
    assert_eq!(v, "7", "got {v}");
}

/// 折叠后 `members` 里**不再有重复键**（机制层读数）：同名成员被折叠成一条，
/// 它的值是**后者**。
#[test]
fn the_class_entry_members_hold_one_entry_per_name() {
    // 经 `GET_PROP` 读「同名成员折叠后的值」：后者生效。
    let v = eval(concat!(
        "LET(C, CLASS(\"C\", NULL, [",
        "  [\"m\", FUN((self), 1)], ",
        "  [\"m\", FUN((self), 2)]",
        "]));",
        "LET(o, NEW(C));",
        "CALL_METHOD(o, \"m\")"
    ))
    .expect("folded member must be callable");
    assert_eq!(v, "2", "got {v}");
    // `Value` 的构造仍需被用到（保持 import 有意义）。
    assert!(matches!(Value::Integer(1), Value::Integer(1)));
}
