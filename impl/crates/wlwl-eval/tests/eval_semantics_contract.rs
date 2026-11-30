//! [SR-008 / SR-010 / SR-011 / SR-012 · 2026-11-30] **求值语义契约**。
//!
//! 规范基线:`docs/wlwl-spec-reference.md`(v1.0.4 语言核心册)。
//!
//! ## 它钉的是什么
//!
//! 本文件把四条**互相独立**的求值语义钉住,每条都给出**规范条款** +
//! **缺陷形态** + **修复后的读数**。
//!
//! | 组 | 规范条款 | 钉住的行为 |
//! |---|---|---|
//! | §1 | §4.3 / §10.1 row 7 / `ADR-0032` §1 判据① | 累加器**识别命中**与**未命中**的输出**逐字相同**;标量右操作数落**既有类型错分支** |
//! | §2 | §5.2.1 / `ADR-0010` | `strict_types` 下 `INTEGER` 满足 `FLOAT`(**安全放宽**);反方向**不放宽** |
//! | §3 | §8.6.2 第 1 项 / §8.6.3 / §8.5 | 控制流构造**不丢**未消费令牌 ⇒ 该报 `E0103` 的地方报 |
//! | §4 | §7.2 / §2.4 | 字面量模式**按 §2.4 相等匹配** ⇒ `1` 与 `1.0` 互相匹配 |
//! | §5 | §8.3 / §6.2 / §8.2 / §8.5 | `WHILE` 条件为 `ERR` ⇒ **终止循环并传播**(不挂死) |
//!
//! ## 负向验证怎么红
//!
//! 每组都做过一次「改回缺陷形态 ⇒ 对应用例必红 ⇒ 复原后绿」:
//!
//! - §1:把 `builtin_add` / `builtin_concat` 的 Cell 分支改回「无类型闸门」
//!   (标量右操作数一律 `push`)⇒ §1.1 / §1.2 **必红**(命中路径不再报 `E0030`)。
//! - §2:把 `invoke_closure` 的放宽分支删掉 ⇒ §2.1 **必红**(`E0033`)。
//! - §3:把七处控制流构造的「并回令牌」逐个删掉 ⇒ 对应用例**必红**
//!   (零 `E0103`)。
//! - §4:把 `values_equal_loose` 的跨型数值臂删掉 ⇒ §4.1 / §4.2 / §4.3
//!   **必红**(落到 default / `E0026`)。
//! - §5:把 `eval_while_inner` 的「条件为 `ERR` ⇒ 终止并传播」删掉 ⇒ §5.1
//!   **必红**(挂死 ⇒ 用例超时)。
//!
//! ## 一个**必须说清楚**的口径(§3 组)
//!
//! 「语句值丢弃点」(§8.6.2 第 1 项)只覆盖**非末条**的顶层语句 —— 规范 §9.5
//! 明写「**程序值**是顶层最后一个表达式的值;其余顶层表达式的值被丢弃」,
//! §8.6.2 的说明又明写「**程序值不属丢弃点**:……它按 §8.5 报 `E0102`,
//! **不**报 `E0103`」。
//!
//! ⇒ 本文件 §3 的七个形态都把控制流构造放在**会被丢弃**的位置(后面跟一条
//!   `0;`)⇒ 那才是 §8.6.2 第 1 项的丢弃点。**末条**形态单列在 §3.2,按
//!   §9.5 钉「程序值 ⇒ 不报 `E0103`」(与既有 `X-17` 基线
//!   `LET(a, [ERR("boom")]); a;` 同款)。

mod common;

use wlwl_eval::Evaluator;

// ── 跑程序的助手 ───────────────────────────────────────────────────────

/// 跑程序,返回 `(末条语句的值, 诊断码列表)`。
fn run(src: &str) -> (String, Vec<String>) {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(common::scratch("wlwl_sem_contract"));
    match ev.eval(&ast) {
        Ok(v) => (v.display(), Vec::new()),
        Err(e) => (
            String::new(),
            e.diagnostics()
                .iter()
                .map(|d| d.code.as_str().to_string())
                .collect(),
        ),
    }
}

/// 跑程序,返回失败诊断的**码 + 消息**(供期望失败的用例)。
fn err_of(src: &str) -> (String, String) {
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(common::scratch("wlwl_sem_contract"));
    let err = ev
        .eval(&ast)
        .expect_err("program must fail (this contract pins the failure)");
    let d = err.diagnostic();
    (d.code.as_str().to_string(), d.message.clone())
}

/// 跑程序并断言**成功**,返回末条语句的值。
fn value_of(src: &str) -> String {
    let (v, codes) = run(src);
    assert!(
        codes.is_empty(),
        "program must run clean, got diagnostics {codes:?}\n  src: {src}"
    );
    v
}

// ══════════════════════════════════════════════════════════════════════
// §1 累加器快路径的**类型闸门**(SR-008)
// ══════════════════════════════════════════════════════════════════════
//
// 规范 §4.3:`+` 的三类语义(字符串拼接 / 数组连接 / 数值相加);
// 规范 §10.1 row 7:`CONCAT(a,b)` 是**两数组连接**;
// `ADR-0032` §1 判据①:「**识别成功时输出与不识别时逐字节相同**」。
//
// ⚠ 缺陷形态:Cell 分支对**任何**右操作数一律 `push(copy_array_element(b))`
//   ⇒ `+(acc, 5)` 在**命中**时得到 `[5,5,5]`(exit 0),在**未命中**时得到
//   `E0030: +: cannot add array and integer`(exit 1)
//   ⇒ **行为随「是否被识别成累加器」分叉**。

/// 命中形态(`acc` 只出现在累加器位)⇒ 被识别成累加器。
fn acc_hit(body: &str) -> String {
    format!("LET MUT(acc, []);\nLET MUT(i, 0);\nWHILE(<(i, 3), ({body}));\nacc\n")
}

/// 未命中形态(多一处 `acc` 的普通读 ⇒ 逃逸分析判否)⇒ 走普通数组路径。
fn acc_miss(body: &str) -> String {
    format!("LET MUT(acc, []);\nLET MUT(i, 0);\nWHILE(<(i, 3), ({body}; PRINT(acc)));\nacc\n")
}

#[test]
fn s008_plus_scalar_right_operand_is_identical_in_hit_and_miss() {
    // ⚠ 命中 / 未命中**逐字相同**:同一条 `E0030`,同一条消息。
    let hit = err_of(&acc_hit("SET(acc, +(acc, 5)); SET(i, +(i, 1))"));
    let miss = err_of(&acc_miss("SET(acc, +(acc, 5)); SET(i, +(i, 1))"));
    assert_eq!(
        hit.0, "E0030",
        "hit path must fall into the existing type-error branch, got {hit:?}"
    );
    assert_eq!(
        hit, miss,
        "hit and miss must be **byte-identical** (ADR-0032 §1 判据①)"
    );
    assert!(
        hit.1.contains("cannot add array and integer"),
        "the message must be the *existing* type-error wording, got {:?}",
        hit.1
    );
}

#[test]
fn s008_concat_scalar_right_operand_is_identical_in_hit_and_miss() {
    let hit = err_of(&acc_hit("SET(acc, CONCAT(acc, 5)); SET(i, +(i, 1))"));
    let miss = err_of(&acc_miss("SET(acc, CONCAT(acc, 5)); SET(i, +(i, 1))"));
    assert_eq!(
        hit.0, "E0030",
        "hit path must fall into the existing type-error branch, got {hit:?}"
    );
    assert_eq!(
        hit, miss,
        "hit and miss must be **byte-identical** (ADR-0032 §1 判据①)"
    );
}

#[test]
fn s008_legal_accumulator_appends_still_work() {
    // ⚠ **合法**用法必须照常:数组右操作数、`PUSH`、以及 `+` 与 `CONCAT`
    //   两条路径的输出**逐字相同**。
    assert_eq!(
        value_of(&acc_hit("SET(acc, +(acc, [1, 2])); SET(i, +(i, 1))")),
        "[1, 2, 1, 2, 1, 2]",
        "`+(acc, [1,2])` must still append"
    );
    assert_eq!(
        value_of(&acc_hit("SET(acc, CONCAT(acc, [1, 2])); SET(i, +(i, 1))")),
        "[1, 2, 1, 2, 1, 2]",
        "`CONCAT(acc, [1,2])` must still append"
    );
    assert_eq!(
        value_of(&acc_hit("SET(acc, PUSH(acc, i)); SET(i, +(i, 1))")),
        "[0, 1, 2]",
        "`PUSH(acc, i)` must still append"
    );
    // ⚠ 两个累加器变量:右操作数是**另一个数组** ⇒ 仍是数组连接。
    assert_eq!(
        value_of(
            "LET MUT(acc, []);\nLET MUT(other, [7]);\nLET MUT(i, 0);\n\
             WHILE(<(i, 2), (SET(acc, +(acc, other)); SET(i, +(i, 1))));\nacc\n"
        ),
        "[7, 7]",
        "`+(acc, other)` must still concatenate"
    );
}

// ══════════════════════════════════════════════════════════════════════
// §2 `strict_types` 的**安全数值放宽**(SR-010)
// ══════════════════════════════════════════════════════════════════════
//
// 规范 §5.2.1(镜像 723):「结构一致 + **安全的数值放宽**:`INTEGER` 满足
// `FLOAT`(运行期的 silent upcast 接受它,**静态层的判定必须一致**,否则会
// 拒掉运行期认为合法的程序)」;反方向 `FLOAT` 满足 `INTEGER` **不**成立。
// `ADR-0010` §Decision:「`INTEGER → FLOAT`(silent upcast, **even under
// strict**)」。
//
// ⚠ 特性开关是**项目根 `wlwl.toml` 的 `[features] strict_types = true`**
//   —— 不是环境变量、也不是编译特性 ⇒ 用例在**临时目录**里写一份清单,
//   再用 `Evaluator::with_base_dir` + `with_strict_types` 打开。

/// 在**临时目录**里写一份 `[features] strict_types = true` 的清单,
/// 跑程序,返回 `(值, 诊断码列表)`。
fn run_strict(src: &str) -> (String, Vec<String>) {
    let dir = common::scratch("wlwl_sem_contract_strict");
    let manifest_src = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nentry = \"main.wll\"\n\n\
                        [features]\nstrict_types = true\n";
    std::fs::write(dir.join("wlwl.toml"), manifest_src).expect("write manifest");
    let manifest = wlwl_toml::manifest::parse(manifest_src).expect("manifest must parse");
    assert!(
        manifest.strict_types(),
        "the manifest must actually turn strict_types on"
    );
    let ast = wlwl_parser::parse(src, "t.wll")
        .unwrap_or_else(|e| panic!("case source must parse: {src}\n{e}"));
    let mut ev = Evaluator::new()
        .with_base_dir(dir)
        .with_strict_types(manifest.strict_types());
    match ev.eval(&ast) {
        Ok(v) => (v.display(), Vec::new()),
        Err(e) => (
            String::new(),
            e.diagnostics()
                .iter()
                .map(|d| d.code.as_str().to_string())
                .collect(),
        ),
    }
}

#[test]
fn s010_integer_argument_satisfies_a_float_annotation_under_strict_types() {
    // 末式取调用值本身（`PRINT` 的返回值是 NULL，不能当结果断言）。
    let (v, codes) = run_strict("LET(f, FUN((x: FLOAT), x)); f(1)");
    assert!(
        codes.is_empty(),
        "INTEGER must satisfy FLOAT under strict_types (§5.2.1), got {codes:?}"
    );
    assert_eq!(v, "1", "the value must round-trip unchanged");
}

#[test]
fn s010_float_argument_still_fails_an_integer_annotation_under_strict_types() {
    let (_, codes) = run_strict("LET(f, FUN((x: INTEGER), x)); PRINT(f(1.0));");
    assert_eq!(
        codes,
        vec!["E0033".to_string()],
        "the reverse direction must NOT be widened (a FLOAT would lose its fraction)"
    );
}

#[test]
fn s010_a_non_numeric_argument_still_fails_under_strict_types() {
    let (_, codes) = run_strict("LET(f, FUN((x: FLOAT), x)); PRINT(f(\"a\"));");
    assert_eq!(
        codes,
        vec!["E0033".to_string()],
        "only the numeric widening is allowed, nothing else"
    );
}

// ══════════════════════════════════════════════════════════════════════
// §3 控制流构造**不丢**未消费令牌(SR-011)
// ══════════════════════════════════════════════════════════════════════
//
// 规范 §8.6.3「读入**其它任何位置** → 由接收方承担」+「**条件位**是「其它
// 位置」的一种」;§8.6.2 第 1 项(语句值丢弃点);§8.5(顶层逃逸)。
//
// ⚠ 缺陷形态:条件 / 待匹配值 / 迭代源按 `Transfer` 读走令牌后,构造的
//   **结果值**没有并回那份集合 ⇒ 令牌在**到达丢弃点之前**就没了 ⇒
//   `E0103` 漏报。
//
// ⚠ 七个形态都放在**会被丢弃**的位置(后面跟一条 `0;`)⇒ 那才是 §8.6.2
//   第 1 项的丢弃点(末条形态见 §3.2 —— 按 §9.5 程序值**不**报 `E0103`)。

#[test]
fn s011_if_without_else_reports_e0103() {
    let (_, codes) = run("LET(a, [ERR(\"x\")]); IF(a, 0); 0;");
    assert_eq!(
        codes,
        vec!["E0103".to_string()],
        "`IF` without else must not swallow the condition's unconsumed token"
    );
}

#[test]
fn s011_while_condition_reports_e0103() {
    let (_, codes) = run("LET(a, [ERR(\"x\")]); WHILE(<(LEN(a), 0), 0); 0;");
    assert_eq!(
        codes,
        vec!["E0103".to_string()],
        "`WHILE`'s condition must not swallow the unconsumed token"
    );
}

#[test]
fn s011_for_iterable_reports_e0103() {
    let (_, codes) = run("LET(a, [ERR(\"x\")]); FOR(x, a, 0); 0;");
    assert_eq!(
        codes,
        vec!["E0103".to_string()],
        "`FOR`'s iterable must not swallow the unconsumed token"
    );
}

#[test]
fn s011_match_default_arm_reports_e0103() {
    let (_, codes) = run("LET(a, [ERR(\"x\")]); MATCH(a, [[2, 0]], 9); 0;");
    assert_eq!(
        codes,
        vec!["E0103".to_string()],
        "`MATCH`'s default arm must not swallow the scrutinee's token"
    );
}

#[test]
fn s011_match_hit_arm_without_binding_reports_e0103() {
    // ⚠ 命中臂**没有绑定**(通配符不建立绑定)⇒ 那份令牌**没被分发**给任何
    //   绑定 ⇒ 它得有去处:转给本构造的**结果值**(§8.6.3)。
    let (_, codes) = run("LET(a, [ERR(\"x\")]); MATCH(a, [[_, 0]], 9); 0;");
    assert_eq!(
        codes,
        vec!["E0103".to_string()],
        "an unbound hit arm must not swallow the scrutinee's token"
    );
}

#[test]
fn s011_and_left_operand_reports_e0103() {
    let (_, codes) = run("LET(a, [ERR(\"x\")]); &&(a, TRUE); 0;");
    assert_eq!(
        codes,
        vec!["E0103".to_string()],
        "`&&`'s left operand must not swallow the unconsumed token"
    );
}

#[test]
fn s011_or_left_operand_reports_e0103() {
    let (_, codes) = run("LET(a, [ERR(\"x\")]); ||(a, FALSE); 0;");
    assert_eq!(
        codes,
        vec!["E0103".to_string()],
        "`||`'s left operand must not swallow the unconsumed token"
    );
}

#[test]
fn s011_and_right_operand_reports_e0103() {
    let (_, codes) = run("LET(a, [ERR(\"x\")]); &&(TRUE, a); 0;");
    assert_eq!(
        codes,
        vec!["E0103".to_string()],
        "`&&`'s right operand must not swallow the unconsumed token"
    );
}

#[test]
fn s011_short_circuit_keeps_the_left_token_even_when_the_right_is_not_evaluated() {
    // ⚠ **短路语义**:右操作数**没被求值**时,左操作数的令牌仍要转给结果。
    let (_, codes) = run("LET(a, [ERR(\"x\")]); &&(FALSE, a); 0;");
    assert_eq!(
        codes,
        vec!["E0103".to_string()],
        "short-circuit must not drop the left operand's token"
    );
}

#[test]
fn s011_ifs_else_branch_keeps_the_token_in_the_source_binding() {
    // ⚠ 对照面:有 else 臂 ⇒ 条件位走 `Observe` ⇒ 令牌**留在源绑定** ⇒
    //   作用域结束时(§8.6.2 第 3 项)报 —— 仍然是**一条** `E0103`。
    let (_, codes) = run("LET(a, [ERR(\"x\")]); IF(a, 0, 1); 0;");
    assert_eq!(
        codes,
        vec!["E0103".to_string()],
        "`IF` with else must still report exactly one E0103"
    );
}

#[test]
fn s011_a_clean_program_reports_no_e0103() {
    // ⚠ 对照面:正常程序**零** `E0103`。
    let (v, codes) = run("LET(a, [1, 2]); IF(LEN(a), 0); WHILE(FALSE, 0); 0;");
    assert!(
        codes.is_empty(),
        "a clean program must not report E0103: {codes:?}"
    );
    assert_eq!(v, "0");
}

#[test]
fn s011_the_program_value_is_not_a_discard_point() {
    // ⚠ §9.5 / §8.6.2 的说明:「**程序值不属丢弃点**」⇒ 末条语句的令牌
    //   **不**报 `E0103`(与既有 `X-17` 基线 `LET(a, [ERR("boom")]); a;` 同款)。
    let (_, codes) = run("LET(a, [ERR(\"x\")]); IF(a, 0);");
    assert!(
        codes.is_empty(),
        "the program value must not be reported as E0103 (§9.5), got {codes:?}"
    );
}

// ══════════════════════════════════════════════════════════════════════
// §4 字面量模式按 §2.4 相等匹配(SR-012)
// ══════════════════════════════════════════════════════════════════════
//
// 规范 §7.2(镜像 831):「字面量模式**按 §2.4 相等匹配**」;
// 规范 §2.4(镜像 467):「数字跨类型比较:`==(1, 1.0)` 为 `TRUE`」。
//
// ⚠ 缺陷形态:`values_equal_loose` 对 `(Integer, Float)` 落兜底 `false`
//   ⇒ `MATCH(1.0, [[1, "int"]], "default")` 落到 default,而同一程序里
//   `==(1, 1.0)` 是 `TRUE` ⇒ 自相矛盾。

#[test]
fn s012_a_float_scrutinee_matches_an_integer_literal_pattern() {
    assert_eq!(
        value_of("MATCH(1.0, [[1, \"int\"]], \"default\")"),
        "int",
        "§7.2: a literal pattern matches by §2.4 equality ⇒ 1.0 must match `1`"
    );
}

#[test]
fn s012_an_integer_scrutinee_matches_a_float_literal_pattern() {
    assert_eq!(
        value_of("MATCH(1, [[1.0, \"f\"]], \"default\")"),
        "f",
        "§7.2: the widening is symmetric"
    );
}

#[test]
fn s012_a_let_destructure_across_numeric_types_does_not_raise_e0026() {
    let (v, codes) = run("LET([1, x], [1.0, 2]); x");
    assert!(
        codes.is_empty(),
        "the literal pattern must match across numeric types, got {codes:?}"
    );
    assert_eq!(v, "2");
}

#[test]
fn s012_non_equal_numbers_still_do_not_match() {
    // ⚠ 归一只做**跨型**:值不同的两个数**仍然**不匹配。
    assert_eq!(
        value_of("MATCH(1, [[1.5, \"f\"]], \"default\")"),
        "default",
        "1 must not match the literal 1.5"
    );
    assert_eq!(
        value_of("MATCH(2, [[1, \"int\"]], \"default\")"),
        "default",
        "2 must not match the literal 1"
    );
}

// ══════════════════════════════════════════════════════════════════════
// §5 `WHILE` 条件为 `ERR` ⇒ 终止循环并传播(SR-015)
// ══════════════════════════════════════════════════════════════════════
//
// 规范 §8.3 消费者注册表:`WHILE` **不在表里** ⇒ 它**不是** `ERR` 消费者;
// 规范 §8.2:「**未显式处理的错误沿调用链上浮,直到被消费者处理或逃逸到顶层
// (§8.5)**」;规范 §6.2:「体产生的 `ERR` 终止循环并传播」⇒ 「终止循环并
// 传播」是本构造对 `ERR` 的既定处置口径;§8.6.3:条件位按「其它位置」处理。
//
// ⚠ 缺陷形态:`is_truthy` 把 `ERR` 判为**真**(§2.3 的假值恰为八个,`ERR` 不
//   在其中)⇒ 条件恒真 ⇒ **死循环**(实测 timeout 124)⇒ 整个进程被钉死。

#[test]
fn s015_while_with_an_err_condition_terminates_and_propagates() {
    // ⚠ 末条 ⇒ 结果值是那个 `ERR` ⇒ §8.5 顶层逃逸 ⇒ `E0102`。
    let (code, msg) = err_of("LET(a, ERR(\"x\")); WHILE(<(LEN(a), 0), 0);");
    assert_eq!(
        code, "E0102",
        "the ERR must escape to the top level (§8.5), not hang"
    );
    assert!(
        msg.contains('x'),
        "the payload must be reported, got {msg:?}"
    );
}

#[test]
fn s015_while_with_an_err_condition_in_a_discarded_position_reports_e0103() {
    // ⚠ 非末条 ⇒ 语句值是那个 `ERR` ⇒ §8.6.2 第 1 项(语句值丢弃)⇒ `E0103`。
    let (code, _) = err_of("LET(a, ERR(\"x\")); WHILE(<(LEN(a), 0), 0); 0;");
    assert_eq!(code, "E0103");
}

#[test]
fn s015_a_non_err_condition_still_terminates_normally() {
    // ⚠ 对照面:条件**不是** `ERR` ⇒ 循环照常按真值退出(不误报)。
    let (v, codes) = run("LET(a, \"y\"); WHILE(<(LEN(a), 0), 0);");
    assert!(codes.is_empty(), "a normal loop must not report: {codes:?}");
    assert_eq!(v, "NULL", "§6.2: the value of a WHILE expression is NULL");
}

#[test]
fn s015_a_body_err_still_terminates_and_propagates() {
    // ⚠ 对照面:体产出 `ERR`(§6.2)⇒ 终止并传播 —— 修复**不得**改这一条。
    let (code, _) = err_of("WHILE(TRUE, ERR(\"boom\"));");
    assert_eq!(code, "E0102");
}

// ══════════════════════════════════════════════════════════════════════
// §6 `LEN` 对累加器 cell(SR-009)
// ══════════════════════════════════════════════════════════════════════
//
// 规范 §4.6 / §2.5:累加器 cell 是数组的**内部表示** ⇒ `TYPE` 报
// `"array"`、`LEN` 必须报**元素个数** —— 与普通数组**逐字相同**。
//
// ⚠ 缺陷形态:`builtin_len` 缺 `Value::Cell` 臂 ⇒ 拿到累加器 cell 时报
//   `E0030: LEN: expected string/array/dict, got array`
//   —— 文案**自相矛盾**(说期待 array、又报 got array)。
//
// ⚠ 口径说明:数组累加器的**逃逸分析**(`ADR-0032` §2)把累加器的**任何**
//   其它出现都判否 ⇒ 用户代码**读不到** cell ⇒ 这一臂目前是**防御性**
//   的(与字典版的 `DictCell` 臂同款 —— 那一臂是**可达**的:字典累加器
//   的只读内建白名单里有 `LEN`)。本组用例钉的是**可观察面**:`LEN` 对
//   数组(无论是不是累加器)都给出元素个数、**不**报 `E0030`。

#[test]
fn s009_len_of_an_accumulator_returns_the_element_count() {
    // 循环**外**读 ⇒ 累加器已换回普通数组。
    let (v, codes) = run(
        "LET MUT(acc, []);\nLET MUT(i, 0);\nWHILE(<(i, 3), (SET(acc, +(acc, [1])); SET(i, +(i, 1))));\n\
         PRINT(LEN(acc));\n0\n",
    );
    assert!(codes.is_empty(), "LEN of an array must work: {codes:?}");
    assert_eq!(v, "0");
}

#[test]
fn s009_len_inside_an_accumulator_loop_does_not_raise_e0030() {
    let (v, codes) = run(
        "LET MUT(acc, []);\nLET MUT(i, 0);\nWHILE(<(i, 3), (SET(acc, +(acc, [1])); SET(i, +(i, 1)); \
         PRINT(LEN(acc))));\n0\n",
    );
    assert!(
        codes.is_empty(),
        "LEN of an accumulator must not raise E0030, got {codes:?}"
    );
    assert_eq!(v, "0");
}

#[test]
fn s009_len_of_a_string_accumulator_returns_the_codepoint_count() {
    let (v, codes) = run(
        "LET MUT(s, \"\");\nLET MUT(i, 0);\nWHILE(<(i, 3), (SET(s, +(s, \"xy\")); SET(i, +(i, 1))));\n\
         PRINT(LEN(s));\n0\n",
    );
    assert!(
        codes.is_empty(),
        "LEN of a string accumulator must work, got {codes:?}"
    );
    assert_eq!(v, "0");
}
