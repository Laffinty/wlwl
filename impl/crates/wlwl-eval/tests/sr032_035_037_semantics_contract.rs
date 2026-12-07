//! SR-032 / SR-035 / SR-037 三条语义修复的**定案契约**。
//!
//! 输入 = 静态审计报告 `docs/plan/wlwl-v0.12.1-static-review-20261128.md`
//! §A2（SR-032）/ §A3（SR-035、SR-037）+ §11.1 的**裁决**（三条都判「修」，
//! 不是「登记」）。⇒ 本文件只钉**修完之后**的行为。
//!
//! ── SR-032｜`CONCAT(String,String)` 与 `INDEX(String)` 的口径 ────────
//!
//! ① **规范 §18.3 明文**：`CONCAT` 的成员签名是 `CONCAT(a, b) -> ARRAY`
//!    （**两数组连接**，§10.4）——**不是**字符串拼接;字符串拼接走 `+`
//!    ⇒ 两个 `STRING` 实参属**类型错** ⇒ `E0030`（**零新增诊断码**）。
//!    迁移写法：`CONCAT(s, t)` → `+(s, t)`。
//!
//! ② `INDEX(String, String)` 的坐标口径 = **码点**，不是字节。
//!    `String::find` 给的是**字节偏移** ⇒ 此前 `INDEX("héllo", "l")` 返回
//!    **4**（字节），而其余字符串下标（`LEN` / `s[i]` / `SUB` / `PAD_*` /
//!    标准库册 §6 的 `INDEX_OF`）**全是码点** ⇒ 同族两套语义。
//!    规范依据：语言核心册 §4.5「字符串接受整数索引，**按码点**返回单字符
//!    字符串」;标准库册 §6「**下标是码点不是字节**」。
//!
//! ── SR-035｜模块顶层静默吞 `Signal::Return` ─────────────────────────
//!
//! 此前模块顶层把 `Signal::Return(_)` 与 `Signal::None` 合并成 `Ok(())`
//! ⇒ **模块加载成功、返回值被丢弃**;同一形态走**程序顶层**会报诊断
//! ⇒ 同族两套语义。修后模块路径**逐字镜像**程序路径：
//! `RETURN <ERR 载荷>` ⇒ `E0102`（§8.5 顶层逃逸）;`RETURN <其它值>` ⇒
//! `E0014`（§6.4「RETURN 用在函数之外」）。
//!
//! ── SR-037｜`PANIC(msg)` 不校验 `msg` 是 STRING/DICT ─────────────────
//!
//! 规范 §8.4 明写「`PANIC(msg)`，`msg` **必须**是字符串或字典」⇒ 实参
//! 类型错 = `E0030`（**复用既有码**;同族 `ERR(e)` **已有**这道校验）。
//!
//! ── 判据纪律 ──────────────────────────────────────────────────────────
//!
//! 期望值**手写自规范**（不是抄本实现输出）;每条缺陷形态都配**对照**用例，
//! 使「修复被撤掉」时**恰好**对应的用例变红（负向验证读数见交付汇报）。

mod common;

use std::path::PathBuf;
use wlwl_eval::Evaluator;

/// 临时目录（已创建好，可直接往里写模块文件）。
fn scratch_dir() -> PathBuf {
    common::scratch("wlwl_sr032_035_037")
}

/// 跑一段 WLWL 源，回它的显示值（诊断回 `!E0030 …` 那种形状）。
fn actual(src: &str) -> String {
    let ast =
        wlwl_parser::parse(src, "t.wll").unwrap_or_else(|e| panic!("case must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(scratch_dir());
    match ev.eval(&ast) {
        Ok(v) => v.display(),
        Err(e) => {
            let code = e.diagnostic().code.as_str();
            if e.diagnostic().message.is_empty() {
                format!("!{code}")
            } else {
                format!("!{code} {}", e.diagnostic().message)
            }
        }
    }
}

/// 把 `module_src` 写成 `<scratch>/mod.wll`，再跑 `main_src`（它 `IMPORT`
/// 那个模块）⇒ 回主程序的显示值。
///
/// ⚠ 模块顶层是**独立的作用域**（§3.2），且走 `eval_module` 这条路径 ——
///   与程序顶层的 `eval` **不是同一条** ⇒ SR-035 的差分只能这样测。
fn actual_with_module(module_src: &str, main_src: &str) -> String {
    let dir = scratch_dir();
    std::fs::write(dir.join("mod.wll"), module_src).expect("write module file");
    let ast = wlwl_parser::parse(main_src, "main.wll")
        .unwrap_or_else(|e| panic!("main must parse: {main_src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(dir);
    match ev.eval(&ast) {
        Ok(v) => v.display(),
        Err(e) => {
            let code = e.diagnostic().code.as_str();
            if e.diagnostic().message.is_empty() {
                format!("!{code}")
            } else {
                format!("!{code} {}", e.diagnostic().message)
            }
        }
    }
}

// ══════════════════════════════════════════════════════════════════════
// SR-032 ① `CONCAT(String, String)` ⇒ `E0030`
// ══════════════════════════════════════════════════════════════════════

/// 两个 `STRING` 实参 ⇒ `E0030`（规范 §18.3 / §10.4：`CONCAT` 是**两数组
/// 连接**）。
#[test]
fn sr032_concat_two_strings_is_e0030() {
    assert_eq!(
        actual(r#"CONCAT("ab", "cd");"#),
        "!E0030 CONCAT: expected (ARRAY, ARRAY), got (string, string)",
        "CONCAT over two strings must be a type error (spec §18.3 / §10.4)"
    );
}

/// 混合形态也是类型错（**不是**「一半拼接」）。
#[test]
fn sr032_concat_mixed_operands_are_e0030() {
    assert_eq!(
        actual(r#"CONCAT("ab", [1]);"#),
        "!E0030 CONCAT: expected (ARRAY, ARRAY), got (string, array)",
        "CONCAT(string, array) must be a type error"
    );
    assert_eq!(
        actual(r#"CONCAT([1], "ab");"#),
        "!E0030 CONCAT: expected (ARRAY, ARRAY), got (array, string)",
        "CONCAT(array, string) must be a type error"
    );
}

/// 对照 ①：**数组**连接逐字不变（`CONCAT` 的规范形态）。
#[test]
fn sr032_concat_two_arrays_is_unchanged() {
    assert_eq!(
        actual("CONCAT([1, 2], [3]);"),
        "[1, 2, 3]",
        "CONCAT over two arrays must still join them"
    );
}

/// 对照 ②：**迁移写法** —— 字符串拼接走 `+`（规范 §18.3：「字符串拼接走
/// `+`」）⇒ 值逐字不变。
#[test]
fn sr032_string_concatenation_migrates_to_plus() {
    assert_eq!(
        actual(r#"+("ab", "cd");"#),
        "abcd",
        "the migration path for CONCAT(s, t) is +(s, t)"
    );
}

/// 对照 ③：累加器形态（`SET(acc, CONCAT(acc, arr))`）逐字不变 —— 那是
/// `ADR-0032` 认的**数组**累加器，与本条无关。
#[test]
fn sr032_concat_accumulator_shape_is_unchanged() {
    assert_eq!(
        actual("LET MUT(acc, [1]); SET(acc, CONCAT(acc, [2])); acc;"),
        "[1, 2]",
        "the array accumulator shape must keep working"
    );
}

// ══════════════════════════════════════════════════════════════════════
// SR-032 ② `INDEX(String, String)` ⇒ **码点**坐标
// ══════════════════════════════════════════════════════════════════════

/// 非 ASCII 前缀 ⇒ 坐标必须是**码点**（此前是字节）。
///
/// `"héllo"` 的码点下标：`h`=1、`é`=2、`l`=3、`l`=4、`o`=5 ⇒ 首个 `"l"`
/// 在 **3**。字节坐标会给 **4**（`é` 占 2 字节）⇒ 判据分叉。
#[test]
fn sr032_index_string_uses_codepoint_coordinates() {
    assert_eq!(
        actual(r#"INDEX("héllo", "l");"#),
        "3",
        "INDEX over a string must report a codepoint coordinate (spec §4.5)"
    );
    assert_eq!(
        actual(r#"INDEX("héllo", "llo");"#),
        "3",
        "the substring case must use the same codepoint coordinate"
    );
}

/// CJK 前缀（3 字节 / 字）⇒ 字节坐标会给 7，码点坐标给 3。
#[test]
fn sr032_index_string_cjk_prefix_is_codepoint_based() {
    assert_eq!(
        actual(r#"INDEX("中文abc", "a");"#),
        "3",
        "a 3-byte-per-char prefix must not shift the reported coordinate"
    );
}

/// 坐标系**自洽**：拿 `INDEX` 的读数去 `SUB` 切，得到的正是那段子串
/// （标准库册 §6：「拿到后可直接 `SUB(s, i, n)` 切出那段子串」）。
///
/// 字节坐标下 `INDEX` 给 4 ⇒ `SUB("héllo", 3, 2)` = `"lo"` ≠ `"ll"` ⇒
/// 旧读数**必红**。
#[test]
fn sr032_index_string_coordinate_is_usable_with_sub() {
    assert_eq!(
        actual(r#"SUB("héllo", -(INDEX("héllo", "l"), 1), 2);"#),
        "ll",
        "the coordinate INDEX reports must be the same coordinate SUB consumes"
    );
}

/// 对照 ①：找不到仍是 `-1`。
#[test]
fn sr032_index_string_not_found_is_minus_one() {
    assert_eq!(
        actual(r#"INDEX("abc", "z");"#),
        "-1",
        "a missing substring must still report -1"
    );
}

/// 对照 ②：**数组**的 `INDEX` 逐字不变（1-based，元素坐标）。
#[test]
fn sr032_index_array_is_unchanged() {
    assert_eq!(
        actual("INDEX([10, 20, 30], 20);"),
        "2",
        "INDEX over an array must keep its 1-based element coordinate"
    );
}

/// 对照 ③：非 `STRING` 的 needle 仍是 `E0030`（类型闸门逐字不变）。
#[test]
fn sr032_index_string_rejects_non_string_needle() {
    assert_eq!(
        actual(r#"INDEX("abc", 1);"#),
        "!E0030 INDEX: STRING index expects STRING needle, got integer",
        "the needle type gate must stay as it was"
    );
}

// ══════════════════════════════════════════════════════════════════════
// SR-035 模块顶层 `Signal::Return` ⇒ 不再静默加载成功
// ══════════════════════════════════════════════════════════════════════

/// 模块顶层 `RETURN <非 ERR 值>` ⇒ `E0014`（与程序顶层**同码**）。
///
/// 修复前：模块**加载成功**、`IMPORT` 站点什么也没看见。
#[test]
fn sr035_module_top_level_return_is_e0014() {
    let got = actual_with_module(
        "LET(x, 1);\nEXPORT([\"x\"]);\nRETURN(1);\n",
        "IMPORT(\"./mod\", [\"x\"]);\nx",
    );
    assert_eq!(
        got, "!E0014 RETURN used outside a function",
        "a module top-level RETURN must not be swallowed (spec §6.4)"
    );
}

/// 模块顶层 `RETURN <ERR 载荷>` ⇒ `E0102`（与程序顶层**同码**）。
///
/// 修复前：模块**加载成功**、那个 `ERR` 被**静默丢弃**（`eval_module` 返回
/// `WlwlResult<()>` ⇒ `IMPORT` 站点**看不到**任何东西 ⇒ 旧注释宣称的
/// 「§12.6 透明传播」从未发生）。
#[test]
fn sr035_module_top_level_return_of_err_is_e0102() {
    let got = actual_with_module(
        "LET(x, 1);\nEXPORT([\"x\"]);\nRETURN(ERR(\"boom\"));\n",
        "IMPORT(\"./mod\", [\"x\"]);\nx",
    );
    assert_eq!(
        got, "!E0102 unhandled ERR escaped to top level: boom",
        "an ERR escaping a module top level must be reported (spec §8.5)"
    );
}

/// 对照 ①：**程序**顶层同形态 ⇒ 同码（`E0014` / `E0102`）。
///
/// ⇒ 这两条把「模块路径 = 程序路径」钉成**同码**，而不是两套语义。
#[test]
fn sr035_program_top_level_return_codes_are_the_baseline() {
    assert_eq!(
        actual("RETURN(1);"),
        "!E0014 RETURN used outside a function",
        "program top-level RETURN must stay E0014"
    );
    assert_eq!(
        actual(r#"RETURN(ERR("boom"));"#),
        "!E0102 unhandled ERR escaped to top level: boom",
        "program top-level RETURN of an ERR must stay E0102"
    );
}

/// 对照 ②：模块**没有**顶层 `RETURN` ⇒ 加载照常成功（不误伤）。
#[test]
fn sr035_module_without_top_level_return_still_loads() {
    let got = actual_with_module(
        "LET(x, 41);\nEXPORT([\"x\"]);\n",
        "IMPORT(\"./mod\", [\"x\"]);\n+(x, 1);",
    );
    assert_eq!(
        got, "42",
        "a module without a top-level RETURN must load fine"
    );
}

/// 对照 ③：**函数体**里的 `RETURN` 照常被消费（模块顶层只拦「逃逸到顶层」
/// 的那一个信号）。
#[test]
fn sr035_return_inside_a_function_is_unaffected() {
    let got = actual_with_module(
        "LET(f, FUN((), RETURN(7)));\nEXPORT([\"f\"]);\n",
        "IMPORT(\"./mod\", [\"f\"]);\nf()",
    );
    assert_eq!(got, "7", "a RETURN inside a function body must still work");
}

/// 对照 ④：程序顶层的 `BREAK` / `CONTINUE` 已是 `E0014`（本条**不动**它们
/// —— 用来证明模块路径的改动没有把这条的口径改掉）。
#[test]
fn sr035_program_top_level_break_is_still_e0014() {
    assert_eq!(
        actual("BREAK();"),
        "!E0014 BREAK or CONTINUE used outside a loop",
        "the BREAK/CONTINUE arm must stay as it was"
    );
}

// ══════════════════════════════════════════════════════════════════════
// SR-037 `PANIC(msg)` 的实参类型校验 ⇒ `E0030`
// ══════════════════════════════════════════════════════════════════════

/// 对照 ①：`STRING` / `DICT` 载荷照常 `E0100`（规范 §8.4）。
#[test]
fn sr037_panic_accepts_string_and_dict() {
    assert_eq!(
        actual(r#"PANIC("boom");"#),
        "!E0100 PANIC: boom",
        "PANIC with a STRING message must stay E0100"
    );
    assert_eq!(
        actual(r#"PANIC(["code": "X"]);"#),
        "!E0100 PANIC: [code: X]",
        "PANIC with a DICT message must stay E0100"
    );
}

/// 非 `STRING` / `DICT` 的实参 ⇒ `E0030`（**复用既有码**，零新增码）。
///
/// 修复前：这些形态一律报 `E0100`（把**类型错**伪装成「用户主动 panic」）
/// ⇒ 与同族 `ERR(e)`（**已有** `E0030` 校验）两套语义。
#[test]
fn sr037_panic_rejects_non_string_dict_payloads() {
    assert_eq!(
        actual("PANIC(42);"),
        "!E0030 PANIC message must be STRING or DICT, got integer",
        "PANIC over an integer must be a type error (spec §8.4)"
    );
    assert_eq!(
        actual("PANIC(TRUE);"),
        "!E0030 PANIC message must be STRING or DICT, got boolean",
        "PANIC over a boolean must be a type error"
    );
    assert_eq!(
        actual("PANIC([1, 2]);"),
        "!E0030 PANIC message must be STRING or DICT, got array",
        "PANIC over an array must be a type error"
    );
    assert_eq!(
        actual("PANIC(NULL);"),
        "!E0030 PANIC message must be STRING or DICT, got null",
        "PANIC over NULL must be a type error"
    );
}

/// 对照 ②：同族 `ERR(e)` 的既有校验**逐字不变**（同码、同措辞族）。
#[test]
fn sr037_err_payload_type_gate_is_unchanged() {
    assert_eq!(
        actual("ERR(42);"),
        "!E0030 ERR payload must be STRING or DICT, got integer",
        "the ERR payload type gate must stay as it was"
    );
}
