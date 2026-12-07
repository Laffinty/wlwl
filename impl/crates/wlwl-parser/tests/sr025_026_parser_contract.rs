// [SR-025 / SR-026] 解析器的两条**裁决落地**契约用例。
//!
//! ── 这两条是什么 ────────────────────────────────────────────────────────
//!
//! 静态审计报告(`docs/plan/wlwl-v0.12.1-static-review-20261128.md` §11.1
//! 裁决台账)把两条解析器缺陷交给实现侧,裁决已定,本文件是它们的行为契约:
//!
//! - **SR-025｜尾逗号接受面超出附录 A.2** —— 裁决:**统一收紧**,报既有
//!   `E0012`(零新增诊断码)。
//! - **SR-026｜字节串字面量作模式被拒**(`E0010`)—— 裁决:**折叠 `BytesLit`
//!   进模式臂**(附录 A.2 的 `Literal` **含** `bytes_lit` ⇒ 现状是实现比
//!   附录**窄**,要补齐)。
//!
//! ── 本文件钉什么 ────────────────────────────────────────────────────────
//!
//! 1. **SR-025**:方括号族的**每一个**列表位(数组字面量 / 字典字面量 /
//!    数组模式 / 字典模式 / `MATCH` 子句表 / 模块名表)都**必须**拒尾逗号,
//!    且**必须**报同一个码 `E0012` ⇒ 「族内口径不一」这件事从此消失。
//! 2. **SR-026**:字节串字面量**必须**能出现在模式位,且脱糖形状**逐字**是
//!    §1.8 规定的 `ARRAY[INTEGER]`(与表达式位同一个脱糖)。
//! 3. **规范面守卫**:附录 A.2 的那几条产生式**必须**还是今天这个样子
//!    (不接受尾逗号 / `Literal` 含 `bytes_lit` / `Pattern` 含 `Literal`)
//!    —— 规范改了,这两条裁决的前提就变了 ⇒ 门禁必须先红。
//!
//! ⚠ 本文件**只钉行为**,不改解析器。
//!
//! ⚠ 「规范面守卫」读的是 `docs/wlwl-spec-reference.md` 本体(规范只有一份,
//! 校验必须对着它做)—— 与 `spec_grammar_consistency.rs` 同一读法。

use std::path::PathBuf;

use wlwl_ast::{Expr, Literal, Pattern};
use wlwl_error::ErrorCode;
use wlwl_parser::parse;

// ─────────────────────────────────────────────────────────────────────
// 工具
// ─────────────────────────────────────────────────────────────────────

/// 解析失败时的诊断码。
///
/// 契约用例不允许「没报错」蒙混过关:能解析成功就 panic。
fn err_code(src: &str) -> ErrorCode {
    match parse(src, "t.wll") {
        Ok(_) => panic!("expected a parse error, but the source parsed: {src:?}"),
        Err(e) => e.diagnostic().code,
    }
}

/// 解析失败时的诊断(取引用用完即弃 ⇒ 直接返回码 + 行 + 列)。
fn err_at(src: &str) -> (ErrorCode, u32, u32, String) {
    let e = parse(src, "t.wll").expect_err("expected a parse error");
    let d = e.diagnostic();
    (d.code, d.location.line, d.location.col, d.message.clone())
}

// ─────────────────────────────────────────────────────────────────────
// SR-025 · 尾逗号
// ─────────────────────────────────────────────────────────────────────

/// SR-025 的**族内口径表**:每一处列表位的「现状 → 裁决后」与对应源码。
///
/// 裁决:一律**拒**,报 `E0012`。
///
/// | 家族 | 裁决前的现状 | 裁决后 |
/// |---|---|---|
/// | 数组字面量 `ArrayLit` | **收**(接受) | 拒 · `E0012` |
/// | 字典字面量 `DictLit` | **收**(接受) | 拒 · `E0012` |
/// | 数组模式 `ArrayPattern` | **收**(接受) | 拒 · `E0012` |
/// | 字典模式 `DictPattern` | **收**(接受) | 拒 · `E0012` |
/// | `MATCH` 子句表 `ClauseArray` | **收**(接受) | 拒 · `E0012` |
/// | 模块名表 `name_array` | 拒(但报 `E0010`) | 拒 · `E0012` |
///
/// ⚠ 报告点名的五处是「数组 / 字典 / 模式 / 子句表 / 导入名表」;「模式」
/// 一族在实现里是**两个**产生式(数组模式 + 字典模式)⇒ 逐处核实后**六处**
/// 一并收紧(见 `trailing_comma_is_rejected_in_every_bracket_list_family`)。
#[test]
fn trailing_comma_is_rejected_in_every_bracket_list_family() {
    let cases: [(&str, &str); 9] = [
        // ── 数组字面量 ──
        ("数组字面量", "LET(x, [1, 2,]);\n"),
        ("数组字面量(单元素)", "LET(x, [1,]);\n"),
        ("数组字面量(嵌套)", "LET(x, [[1, 2], [3,],]);\n"),
        // ── 字典字面量 ──
        ("字典字面量", "LET(x, [\"a\": 1, \"b\": 2,]);\n"),
        // ── 数组模式 ──
        ("数组模式", "LET([a, b,], v);\n"),
        ("数组模式(MATCH 子句内)", "MATCH(x, [[[1,], \"hit\"]]);\n"),
        // ── 字典模式 ──
        ("字典模式", "LET([\"a\": v,], x);\n"),
        // ── MATCH 子句表 ──
        ("MATCH 子句表", "MATCH(x, [[1, \"a\"],]);\n"),
        // ── 模块名表 ──
        ("模块名表(IMPORT)", "IMPORT(\"m\", [\"a\",]);\n"),
    ];
    for (family, src) in cases {
        assert_eq!(
            err_code(src),
            ErrorCode::E0012,
            "「{family}」的尾逗号必须报 E0012(附录 A.2 的列表产生式不接受尾逗号),源码: {src:?}"
        );
    }
}

/// **边界**用例:`MATCH` 子句的**体**不是列表。
///
/// 附录 A.2 的 `Clause = "[" Pattern "," Expression "]"` ⇒ 子句体里**恰好**
/// 两个槽位 ⇒ `[1, "a",]` 里的那个尾逗号不是「列表的尾逗号」,而是「多了一个
/// 逗号」⇒ 报 `E0011`(期待 `]` 却在 `]` 前看到 `,`)。
///
/// 这条把**族边界**钉住:`E0012` 只管**列表产生式**的尾逗号。
#[test]
fn a_trailing_comma_inside_a_match_clause_body_is_not_a_list_trailing_comma() {
    assert_eq!(
        err_code("MATCH(x, [[1, \"a\",],]);\n"),
        ErrorCode::E0011,
        "子句体不是列表产生式 ⇒ 多出的逗号报 E0011(期待 `]`),不报 E0012"
    );
}

/// `EXPORT` / `SEALED` 与 `IMPORT` 共用名表解析 ⇒ 同一条判据。
#[test]
fn trailing_comma_is_rejected_in_export_and_sealed_name_lists() {
    for src in ["EXPORT([\"a\",]);\n", "SEALED([\"a\",]);\n"] {
        assert_eq!(
            err_code(src),
            ErrorCode::E0012,
            "模块名表的尾逗号必须报 E0012,源码: {src:?}"
        );
    }
}

/// 诊断**必须指向那个尾逗号**,且消息要说清是「多了一个逗号」。
///
/// ⚠ 位置很重要:尾逗号在**最后一个元素之后**、右括号之前 ⇒ 报在右括号上
/// 会让用户以为「少了个元素」。
#[test]
fn trailing_comma_diagnostic_points_at_the_comma() {
    let (code, line, col, message) = err_at("LET(x, [1, 2,]);\n");
    assert_eq!(code, ErrorCode::E0012);
    assert_eq!(
        (line, col),
        (1, 13),
        "诊断必须指向那个尾逗号(`[1, 2,]` 里的第 13 列),实际: {line}:{col}"
    );
    assert!(
        message.contains("trailing"),
        "消息必须点明这是尾逗号,实际: {message}"
    );
}

/// 同一族的**正面**用例:去掉尾逗号后,同一份程序必须照常解析。
///
/// 这条是收紧的**另一半**:收紧的是「多一个逗号」,不是「列表本身」。
#[test]
fn lists_without_a_trailing_comma_still_parse() {
    let cases: [(&str, &str); 11] = [
        ("数组字面量", "LET(x, [1, 2]);\n"),
        ("数组字面量(空)", "LET(x, []);\n"),
        ("数组字面量(单元素)", "LET(x, [1]);\n"),
        ("字典字面量", "LET(x, [\"a\": 1, \"b\": 2]);\n"),
        ("嵌套字面量", "LET(x, [[1, 2], [\"a\": 3]]);\n"),
        ("数组模式", "LET([a, b], v);\n"),
        ("数组模式(单元素)", "LET([a], v);\n"),
        ("字典模式", "LET([\"a\": v], x);\n"),
        ("MATCH 子句表", "MATCH(x, [[1, \"a\"], [2, \"b\"]]);\n"),
        ("MATCH 子句表(单子句)", "MATCH(x, [[1, \"a\"]]);\n"),
        ("模块名表", "IMPORT(\"m\", [\"a\", \"b\"]);\n"),
    ];
    for (shape, src) in cases {
        assert!(
            parse(src, "t.wll").is_ok(),
            "合法形态「{shape}」不得被误拒,源码: {src:?}"
        );
    }
}

/// `*rest` **不是**尾逗号 —— 附录 A.2 的 `ArrayPattern` 明写
/// `"[" [ Pattern { "," Pattern } [ "," "*" identifier ] ] "]"` ⇒
/// `,` 后面跟的是 `*name`,那是**捕余**,是合法的。
///
/// ⚠ 这条专门防「收紧收过头」:把 `, *rest` 也拒掉会让附录 A.2 的这条
/// 可选分支永远不可达。
#[test]
fn a_rest_pattern_is_not_a_trailing_comma() {
    for src in [
        "LET([a, b, *rest], v);\n",
        "LET([a, *rest], v);\n",
        "MATCH(x, [[[1, *rest], \"hit\"]]);\n",
    ] {
        assert!(
            parse(src, "t.wll").is_ok(),
            "`*rest` 是捕余(附录 A.2 的 ArrayPattern 明写),不是尾逗号,不得被拒,源码: {src:?}"
        );
    }
}

/// 收紧**只发生在方括号族** —— 圆括号族(实参表)的既有行为不变。
///
/// `F(1,)` 在裁决前后都报 `E0010`(实参位期待表达式)⇒ 本条钉住「别顺手
/// 改了别的族」,也让差异登记能写清范围。
#[test]
fn call_argument_lists_are_untouched_by_the_tightening() {
    for src in ["F(1,);\n", "PRINT(1,);\n"] {
        assert_eq!(
            err_code(src),
            ErrorCode::E0010,
            "实参表的尾逗号不在本次收紧范围内(报 E0010,与裁决前一致),源码: {src:?}"
        );
    }
}

// ─────────────────────────────────────────────────────────────────────
// SR-026 · 字节串字面量作模式
// ─────────────────────────────────────────────────────────────────────

/// 字节串字面量**必须**能作模式(附录 A.2:`Pattern` 含 `Literal`,
/// `Literal` 含 `bytes_lit`)。
///
/// 裁决前报 `E0010 expected pattern` ⇒ 实现比附录**窄** ⇒ 本条把它补齐。
#[test]
fn a_bytes_literal_is_accepted_as_a_match_pattern() {
    let src = "MATCH(b\"AB\", [[b\"AB\", \"hit\"]], \"no\");\n";
    let ast = parse(src, "t.wll").expect("字节串字面量必须能作模式(附录 A.2)");
    let clauses = match &ast {
        Expr::Match { clauses, .. } => clauses,
        other => panic!("expected MATCH, got {other:?}"),
    };
    assert_eq!(clauses.len(), 1, "MATCH 只有一个子句");
    match &clauses[0].pattern {
        // §1.8:「字节串字面量在语法分析阶段脱糖成 `ARRAY[INTEGER]`(元素为
        // 各字节的整数值)」⇒ 模式位是**同形**的脱糖:元素为各字节整数的
        // **字面量模式**的数组模式。
        Pattern::Array(items, rest, _) => {
            assert!(rest.is_none(), "字节串脱糖出来的数组模式没有捕余");
            assert_eq!(items.len(), 2, "`b\"AB\"` 是两个字节");
            match &items[0] {
                Pattern::Literal(Literal::Integer(b), _) => assert_eq!(*b, 65, "'A' = 65"),
                other => panic!("第一个元素应是整数字面量模式, got {other:?}"),
            }
            match &items[1] {
                Pattern::Literal(Literal::Integer(b), _) => assert_eq!(*b, 66, "'B' = 66"),
                other => panic!("第二个元素应是整数字面量模式, got {other:?}"),
            }
        }
        other => panic!("字节串模式应是脱糖后的数组模式, got {other:?}"),
    }
}

/// 模式位与表达式位的脱糖**必须同形** —— 这是 §1.8「在语法分析阶段脱糖成
/// `ARRAY[INTEGER]`」的字面要求。
///
/// 表达式位(`b"AB"` 作值)⇒ `Expr::Array([65, 66])`;
/// 模式位(`b"AB"` 作模式)⇒ `Pattern::Array([Literal(65), Literal(66)])`。
///
/// ⇒ 二者的**值形状**逐字相同 ⇒ 按 §7.2 的结构匹配 + §2.4 的数组深度相等
/// (数字跨类型)走 ⇒ **逐字节**比,不另造口径。
#[test]
fn the_bytes_desugaring_is_identical_on_the_expression_and_pattern_sides() {
    let ast = parse("LET(v, b\"AB\");\n", "t.wll").expect("字节串表达式必须能解析");
    let value = match &ast {
        Expr::Let { value, .. } => value.as_ref(),
        other => panic!("expected Let, got {other:?}"),
    };
    match value {
        Expr::Array { items, .. } => {
            assert_eq!(items.len(), 2, "`b\"AB\"` 是两个字节");
            match &items[0] {
                Expr::Literal(Literal::Integer(b), _) => assert_eq!(*b, 65),
                other => panic!("第一个元素应是整数字面量, got {other:?}"),
            }
            match &items[1] {
                Expr::Literal(Literal::Integer(b), _) => assert_eq!(*b, 66),
                other => panic!("第二个元素应是整数字面量, got {other:?}"),
            }
        }
        other => panic!("字节串表达式应脱糖成数组, got {other:?}"),
    }
}

/// 字节串字面量在**其它模式位**也必须被收下(它们都走同一条 `parse_pattern`)。
///
/// - `LET` 解构模式(`§3.1`)
/// - 数组模式的元素位(`§7.2`)
/// - 字典模式的**键**位 —— 附录 A.2 的 `DictPattern` 键是 `Expression`,
///   而 §1.8 的字节串脱糖是**表达式** ⇒ 键位拿到的是 `ARRAY[INTEGER]`。
#[test]
fn a_bytes_literal_is_accepted_in_every_pattern_position() {
    let cases: [(&str, &str); 4] = [
        ("LET 解构模式", "LET([b\"AB\"], v);\n"),
        ("数组模式的元素位", "LET([b\"AB\", x], v);\n"),
        ("字典模式的键位", "LET([b\"AB\": v], x);\n"),
        (
            "MATCH 子句的模式位",
            "MATCH(b\"AB\", [[b\"AB\", \"hit\"]]);\n",
        ),
    ];
    for (shape, src) in cases {
        assert!(
            parse(src, "t.wll").is_ok(),
            "「{shape}」必须接受字节串字面量(附录 A.2:Pattern 含 Literal,Literal 含 bytes_lit),源码: {src:?}"
        );
    }
}

/// 字典模式键位的字节串**必须**是**表达式**读法(§1.8 的 `ARRAY[INTEGER]`),
/// 不是模式读法。
///
/// ⚠ 键位在附录 A.2 里是 `Expression` ⇒ 脱糖后应是 `Expr::Array`;
/// 若错成模式读法,键的值形状就与字面量键(`"a"` ⇒ `Literal::String`)不同族。
#[test]
fn a_bytes_literal_dict_key_keeps_the_expression_reading() {
    let ast = parse("LET([b\"AB\": v], x);\n", "t.wll").expect("必须能解析");
    let entries = match &ast {
        Expr::LetPattern { pattern, .. } => match &**pattern {
            Pattern::Dict(entries, _) => entries,
            other => panic!("expected a dict pattern, got {other:?}"),
        },
        other => panic!("expected LetPattern, got {other:?}"),
    };
    assert_eq!(entries.len(), 1, "字典模式只有一个键");
    match &entries[0].0 {
        Expr::Array { items, .. } => {
            assert_eq!(items.len(), 2, "`b\"AB\"` 是两个字节");
            match &items[0] {
                Expr::Literal(Literal::Integer(b), _) => assert_eq!(*b, 65),
                other => panic!("第一个元素应是整数字面量, got {other:?}"),
            }
        }
        other => panic!("键应是脱糖后的数组表达式, got {other:?}"),
    }
}

/// 反向守卫:字节串字面量在**不是**模式的位置**不得**被放进来。
///
/// 收紧/补齐都只针对模式位:实参位上的 `b"..."` 仍是表达式(§1.8 的脱糖),
/// 不得被误当成模式而改变形状。
#[test]
fn a_bytes_literal_outside_a_pattern_slot_stays_an_expression() {
    let ast = parse("F(b\"AB\");\n", "t.wll").expect("实参位必须能解析");
    match &ast {
        Expr::Call { args, .. } => {
            assert_eq!(args.len(), 1);
            assert!(
                matches!(args[0], Expr::Array { .. }),
                "实参位上的字节串仍是表达式(脱糖成 ARRAY[INTEGER]),不得变成模式"
            );
        }
        other => panic!("expected Call, got {other:?}"),
    }
}

// ─────────────────────────────────────────────────────────────────────
// 规范面守卫(附录 A.2)
// ─────────────────────────────────────────────────────────────────────

/// 规范文件(相对 `impl/crates/wlwl-parser`)。
fn spec_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("docs")
        .join("wlwl-spec-reference.md")
}

fn spec_text() -> String {
    let p = spec_path();
    std::fs::read_to_string(&p).unwrap_or_else(|e| {
        panic!(
            "cannot read the spec at {}: {e}\n\
             A guard that silently skips when the spec is missing is exactly the \
             failure mode this file exists to remove.",
            p.display()
        )
    })
}

/// 抽出附录 A.2 的文法块(含 `Program` 赋值的那一个)。
fn appendix_a_block(spec: &str) -> String {
    let mut cur: Option<Vec<&str>> = None;
    let mut blocks: Vec<String> = Vec::new();
    for line in spec.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            match cur.take() {
                None => cur = Some(Vec::new()),
                Some(b) => blocks.push(b.join("\n")),
            }
        } else if let Some(b) = cur.as_mut() {
            b.push(line);
        }
    }
    for b in &blocks {
        if b.lines().any(|l| l.trim_start().starts_with("Program")) && b.contains('=') {
            return b.clone();
        }
    }
    panic!("appendix A's grammar block (the one defining `Program`) was not found")
}

/// 归一化:压掉多余空白、统一引号,让两条写法不同的同义产生式能比出「一样」。
fn normalize(s: &str) -> String {
    s.replace('\'', "\"")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// 抽出 `Name = body .` 产生式(支持 `|` 换行续写)。
fn productions_in(block: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur: Option<(String, Vec<String>)> = None;
    for raw in block.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match &mut cur {
            None => {
                if let Some((lhs, rest)) = line.split_once('=') {
                    let name = lhs.trim().to_string();
                    let rest = rest.trim().to_string();
                    if let Some(body) = rest.strip_suffix('.') {
                        out.push((name, normalize(body)));
                    } else {
                        cur = Some((name, vec![normalize(&rest)]));
                    }
                }
            }
            Some((name, parts)) => {
                if let Some(body) = line.strip_suffix('.') {
                    parts.push(normalize(body));
                    out.push((name.clone(), normalize(&parts.join(" "))));
                    cur = None;
                } else {
                    parts.push(normalize(line));
                }
            }
        }
    }
    out
}

fn production(block: &str, name: &str) -> String {
    productions_in(block)
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, b)| b)
        .unwrap_or_else(|| panic!("appendix A no longer defines `{name}`"))
}

/// SR-025 的**规范前提**:附录 A.2 的六个列表产生式必须还是「逗号只作分隔符」
/// 那个样子 —— 元素表一律是 `X { "," X }`,**没有**尾逗号的写法。
///
/// ⚠ 这条是**前提守卫**:SR-025 的裁决是「按附录 A.2 收紧」⇒ 附录 A.2 一旦
/// 改了(比如给尾逗号开口子),本文件的两条裁决都失去依据 ⇒ 必须先红。
#[test]
fn appendix_a2_list_productions_admit_no_trailing_comma() {
    let spec = spec_text();
    let block = appendix_a_block(&spec);
    let expected: [(&str, &str); 6] = [
        ("ArrayLit", r#""[" [ Expression { "," Expression } ] "]""#),
        (
            "DictLit",
            r#""[" Key ":" Expression { "," Key ":" Expression } ]""#,
        ),
        ("ClauseArray", r#""[" [ Clause { "," Clause } ] "]""#),
        ("name_array", r#""[" [ NameItem { "," NameItem } ] "]""#),
        (
            "ArrayPattern",
            r#""[" [ Pattern { "," Pattern } [ "," "*" identifier ] ] "]""#,
        ),
        (
            "DictPattern",
            r#""[" Expression ":" Pattern { "," Expression ":" Pattern } ]""#,
        ),
    ];
    for (name, want) in expected {
        let got = production(&block, name);
        assert_eq!(
            got, want,
            "附录 A.2 的 `{name}` 与本文件依据的形状不一致 —— SR-025 的裁决前提变了,\
             请重新核对后再改这里"
        );
    }
}

/// SR-026 的**规范前提**:附录 A.2 的 `Literal` 必须含 `bytes_lit`,
/// 且 `Pattern` 必须含 `Literal`。
///
/// ⚠ 同上:这两条是 SR-026 裁决(「实现比附录窄 ⇒ 补齐」)的全部依据。
#[test]
fn appendix_a2_literal_admits_bytes_lit_and_pattern_admits_literal() {
    let spec = spec_text();
    let block = appendix_a_block(&spec);
    let literal = production(&block, "Literal");
    assert!(
        literal.contains("bytes_lit"),
        "附录 A.2 的 `Literal` 必须含 `bytes_lit`(SR-026 的依据),实际: {literal}"
    );
    let pattern = production(&block, "Pattern");
    assert!(
        pattern.contains("Literal"),
        "附录 A.2 的 `Pattern` 必须含 `Literal`(SR-026 的依据),实际: {pattern}"
    );
}
