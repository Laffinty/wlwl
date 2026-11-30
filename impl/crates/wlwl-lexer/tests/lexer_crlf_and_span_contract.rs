//! [SR-005 / SR-007 / SR-007b 修复 2026-11-30] **换行词法契约 + 插值体坐标契约**。
//!
//! ## 它钉的是什么
//!
//! 规范基线 = v1.0.4 语言册（`docs/wlwl-spec-reference.md` 合并镜像）：
//!
//! - **§1.1 词法**：「换行可以是 `\n`、`\r\n` 或 `\r`,三者等价」⇒ ① 裸 CR
//!   是**换行**（不是普通字符）⇒ 附录 A.2 的 `string_element` /
//!   `bytes_element` 把它**排除** ⇒ 裸 CR 在字符串/字节串里与 LF 一样是
//!   **未闭合**（E0002）；② 三种换行的**行列簿记**也该等价（否则 CR-only
//!   文件的诊断行号全错）。
//! - **§11.1 诊断**：诊断要带「位置(文件、行列)与源行摘录」⇒ 插值体里的
//!   诊断**不得**指向内层缓冲的假坐标（1:1 起）。
//!
//! 本文件钉住七件事：
//!
//! 1. 裸 CR 在**字符串**字面量里 ⇒ `E0002`（缺陷形态：被收进字符串值，
//!    `PRINT(CODEPOINTS("a\rb"));` 打印 `[97, 13, 98]` 且 rc=0）；
//! 2. 裸 CR 在**字节串**字面量里 ⇒ `E0002`（同款缺陷）；
//! 3. **CRLF** 在字符串里 ⇒ 仍 `E0002`（不得被改回「接受」）；
//! 4. 三种换行在 **token 间 / 块注释内** 等价 —— **kind 与行列都等价**；
//! 5. **CR-only 文件**第 3 行的位置 ⇒ 行号 **3**（不是 1）：既钉 token 的
//!    span，也钉一条**词法期诊断**（E0001）的行列；
//! 6. **插值体**在第 10 行 ⇒ 内层 token 的 span 指向第 10 行（且 token
//!    **内容**不变）；内层 lexer 自己报的错也指向第 10 行；
//! 7. **非插值**路径的多行程序行号**不变**（回归守卫）。
//!
//! ## 负向验证（怎么红）
//!
//! | 改回缺陷形态 | 必红的用例 |
//! |---|---|
//! | `read_string` / `read_bytes` 的兜底分支不判裸 CR | 例 1、例 2 |
//! | `bump()` 不对 `\r` 进位行号 | 例 4、例 5、例 7（CR 变体） |
//! | `bump()` 对 `\r` **和** `\n` 各进位一次（CRLF 双重进位） | 例 3、例 4 |
//! | `read_interp_body` 不做 span 平移 | 例 6 |
//!
//! ## 已知缺口（**不在**本文件的责任面内）
//!
//! - `//` 行注释只在 `\n` 处结束（裸 CR 不结束它）⇒ CR-only 文件里的
//!   `//` 注释会吞掉余下全文。这条**没有**被本文件钉住（改它属于行为变更，
//!   不在本次三条修复的授权面内）⇒ 见交付报告的「意外发现」。
//! - 源行**摘录**由 `wlwl_error::extract_line` 提供，它只按 `\n` 切行 ⇒
//!   CR-only 文件第 2 行起的诊断**没有**摘录、CRLF 文件的摘录带一个尾随
//!   `CR`。该函数在 `wlwl-error` crate（本次不动的文件面）⇒ 见交付报告。

use wlwl_lexer::{lex, Token, TokenKind};

/// 词法结果 + 位置（kind 之外的另一半）。
fn kinds_and_spans(src: &str) -> Vec<(TokenKind, (u32, u32, u32, u32))> {
    lex(src, "t.wll")
        .unwrap_or_else(|e| panic!("source must lex: {src:?}\n{}", e.diagnostic().message))
        .into_iter()
        .map(|t| (t.kind, t.span))
        .collect()
}

/// 找出某个标识符 token 的 span（第一个匹配的）。
fn span_of_ident(toks: &[Token], name: &str) -> (u32, u32, u32, u32) {
    toks.iter()
        .find_map(|t| match &t.kind {
            TokenKind::Ident(n) if n == name => Some(t.span),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no identifier {name:?} in {toks:?}"))
}

/// 某个标识符的**全部** span（同名出现多次时用）。
fn all_spans_of_ident(toks: &[Token], name: &str) -> Vec<(u32, u32, u32, u32)> {
    toks.iter()
        .filter_map(|t| match &t.kind {
            TokenKind::Ident(n) if n == name => Some(t.span),
            _ => None,
        })
        .collect()
}

/// 诊断的 (line, col)。
///
/// ⚠ `wlwl-error` **不是**本 crate 的 dev-dependency（本次不动 `Cargo.toml`）
///   ⇒ 这里刻意**不写** `wlwl_error::…` 的类型名：字段访问与方法调用
///   不需要点名类型，链接由 `wlwl-lexer` 的依赖关系解决。
macro_rules! loc_of {
    ($err:expr) => {{
        let d = $err.diagnostic();
        (d.location.line, d.location.col)
    }};
}

// ── 例 1 · SR-005：裸 CR 在字符串里 ⇒ E0002 ──────────────────────

/// 裸 CR 是**换行**（§1.1）⇒ 字符串字面量里出现它 = 未闭合。
///
/// 缺陷形态：兜底分支 `Some(b) => { s_bytes.push(b); self.bump(); }` 把裸 CR
/// **收进字符串值** ⇒ `PRINT(CODEPOINTS("a\rb"));` 打印 `[97, 13, 98]`、
/// rc=0（LF/CRLF 版本则是 E0002 / rc=3）。
#[test]
fn bare_cr_inside_a_string_literal_is_e0002() {
    let err = lex("PRINT(\"a\rb\");", "t.wll").expect_err("a bare CR must not be swallowed");
    assert_eq!(
        err.diagnostic().code.as_str(),
        "E0002",
        "a bare CR inside a string literal is an unterminated string (spec §1.1)"
    );
    // 位置落在**字符串开始**处（与 LF / CRLF 版本同口径）。
    assert_eq!(
        loc_of!(err),
        (1, 7),
        "the diagnostic points at the opening quote"
    );
}

/// 反向守卫：想放 CR 只能写**转义** `\r`（附录 A.2 的转义集合里有它）。
#[test]
fn escaped_cr_inside_a_string_literal_is_still_fine() {
    let toks = lex("PRINT(\"a\\rb\");", "t.wll").expect("an escaped CR is a legal string element");
    let lit = toks
        .iter()
        .find_map(|t| match &t.kind {
            TokenKind::StringLit(s) => Some(s.as_str()),
            _ => None,
        })
        .expect("a plain string literal");
    assert_eq!(lit, "a\rb", "the escape must yield a CR byte in the value");
}

// ── 例 2 · SR-005：裸 CR 在字节串里 ⇒ E0002 ─────────────────────

/// 字节串的文法（附录 A.2 `bytes_element`）与字符串**同样**排除裸 CR。
#[test]
fn bare_cr_inside_a_byte_string_literal_is_e0002() {
    let err = lex("PRINT(b\"a\rb\");", "t.wll").expect_err("a bare CR must not be swallowed");
    assert_eq!(
        err.diagnostic().code.as_str(),
        "E0002",
        "a bare CR inside a byte string literal is an unterminated byte string (spec §1.1)"
    );
}

/// 反向守卫：字节串的 `\r` **转义**仍然合法。
#[test]
fn escaped_cr_inside_a_byte_string_literal_is_still_fine() {
    let toks = lex("PRINT(b\"a\\rb\");", "t.wll").expect("an escaped CR is a legal byte element");
    let lit = toks
        .iter()
        .find_map(|t| match &t.kind {
            TokenKind::BytesLit(b) => Some(b.clone()),
            _ => None,
        })
        .expect("a byte string literal");
    assert_eq!(lit, vec![b'a', b'\r', b'b']);
}

// ── 例 3 · SR-005：CRLF 在字符串里 ⇒ 仍 E0002（不得回归成「接受」）──

/// CRLF 出现在字符串**内部**同样是非法换行 —— 现状已经报 E0002，本次
/// 改动**不得**把它改回「接受」。
#[test]
fn crlf_inside_a_string_literal_is_still_e0002() {
    let err = lex("PRINT(\"a\r\nb\");", "t.wll").expect_err("a CRLF must not be swallowed");
    assert_eq!(
        err.diagnostic().code.as_str(),
        "E0002",
        "a CRLF inside a string literal is an unterminated string"
    );
}

/// LF 版是基线（三个版本必须**同码**）。
#[test]
fn lf_inside_a_string_literal_is_e0002() {
    let err = lex("PRINT(\"a\nb\");", "t.wll").expect_err("an LF must not be swallowed");
    assert_eq!(err.diagnostic().code.as_str(), "E0002");
}

/// CRLF 在**字节串**里同理。
#[test]
fn crlf_inside_a_byte_string_literal_is_still_e0002() {
    let err = lex("PRINT(b\"a\r\nb\");", "t.wll").expect_err("a CRLF must not be swallowed");
    assert_eq!(err.diagnostic().code.as_str(), "E0002");
}

// ── 例 4 · §1.1：三种换行在 token 间 / 块注释内等价（kind + 行列）──

/// 三种换行产生的 token 序列**与行列簿记**全同。
///
/// ⚠ 口径依据：§1.1「三者等价」+ §11.1「诊断要带准确的位置」⇒ 行列簿记
/// 也属于「词法等价」的一部分。缺陷形态：裸 CR 不进位行号（CR-only 文件
/// 的诊断行号全错）、CRLF 若双重进位则整体偏移一行。
#[test]
fn lf_crlf_and_cr_are_equivalent_in_kind_and_in_line_col() {
    let lf = kinds_and_spans("LET a 1\nPRINT a\n");
    let crlf = kinds_and_spans("LET a 1\r\nPRINT a\r\n");
    let cr = kinds_and_spans("LET a 1\rPRINT a\r");
    assert_eq!(
        lf, crlf,
        "CRLF must lex identically to LF (kind and line/col)"
    );
    assert_eq!(
        lf, cr,
        "a bare CR must lex identically to LF (kind and line/col)"
    );
}

/// 块注释**内部**的换行：CRLF 与裸 CR 都只算一个换行。
#[test]
fn newlines_inside_a_block_comment_are_equivalent() {
    let lf = kinds_and_spans("/* a\nb */ PRINT 1");
    assert_eq!(
        kinds_and_spans("/* a\r\nb */ PRINT 1"),
        lf,
        "CRLF in a block comment"
    );
    assert_eq!(
        kinds_and_spans("/* a\rb */ PRINT 1"),
        lf,
        "a bare CR in a block comment"
    );
}

// ── 例 5 · SR-007b：CR-only 文件的行号 ──────────────────────────

/// CR-only 文件：第三行的东西在**第 3 行**（不是第 1 行）。
///
/// 缺陷形态：`bump()` 只在 `\n` 时进位 ⇒ 裸 CR 被 `skip_whitespace` 当普通
/// 空白吃掉 ⇒ 第 N 行仍报 line 1（E0020 报 `1:27`，应为 `3:7`）。
#[test]
fn a_cr_only_file_keeps_its_line_numbers() {
    let src = "PRINT(1);\rPRINT(2);\rPRINT(undefined_zzz);\r";
    let toks = lex(src, "t.wll").expect("a CR-only file must lex");
    assert_eq!(
        span_of_ident(&toks, "undefined_zzz"),
        (3, 7, 3, 20),
        "the third line's identifier must sit on line 3, column 7"
    );
    // 第二行同理（防止「只修了最后一行」这种半吊子修法）。
    assert_eq!(
        all_spans_of_ident(&toks, "PRINT"),
        vec![(1, 1, 1, 6), (2, 1, 2, 6), (3, 1, 3, 6)],
        "each PRINT must sit on its own line"
    );
}

/// 同一件事在**诊断**面：CR-only 文件第 3 行的词法错误报 `3:7`。
#[test]
fn a_cr_only_file_reports_the_right_line_in_a_diagnostic() {
    let src = "PRINT(1);\rPRINT(2);\rPRINT(@);\r";
    let err = lex(src, "t.wll").expect_err("`@` is an illegal character");
    assert_eq!(err.diagnostic().code.as_str(), "E0001");
    assert_eq!(
        loc_of!(err),
        (3, 7),
        "the diagnostic must point at line 3, not line 1"
    );
}

// ── 例 6 · SR-007：插值体的坐标 ──────────────────────────────────

/// 造一个「插值体在第 10 行」的源文件。
fn source_with_interp_on_line_10(interp: &str) -> String {
    let mut src = String::new();
    for i in 1..=9 {
        src.push_str(&format!("LET(v{i}, {i});\n"));
    }
    src.push_str(interp);
    src.push('\n');
    src
}

/// 插值体在第 10 行 ⇒ 内层 token 的 span 指向第 10 行（**内容不变**）。
///
/// 缺陷形态：`read_interp_body` 把内层缓冲重新词法化，内层 span 以**内层
/// 字符串**为基准（1:1 起）且**无任何重映射** ⇒ E0020 报 `1:1`
/// （应为 12:8）。
#[test]
fn an_interpolation_body_on_line_10_keeps_line_10() {
    let src = source_with_interp_on_line_10("PRINT(\"${undefined_name_here}\");");
    let toks = lex(&src, "t.wll").expect("the interpolation must lex");
    // 内容不变（平移只动位置）。
    assert_eq!(
        span_of_ident(&toks, "undefined_name_here"),
        (10, 10, 10, 29),
        "the inner identifier must be reported on line 10 at its outer column"
    );
    // 内层 token **确实**在 token 流里（不是被丢掉了）。
    assert!(toks
        .iter()
        .any(|t| matches!(&t.kind, TokenKind::Ident(n) if n == "undefined_name_here")));
}

/// 插值体**跨行**时：内层第 2 行 ↦ 外层第 (基座行 + 1) 行，列原样保留。
///
/// 内层的换行与外层的换行是**同一批字节** ⇒ 外层那一行从第 1 列重新开始。
#[test]
fn a_multiline_interpolation_body_advances_by_its_relative_line() {
    let src = source_with_interp_on_line_10("PRINT(\"${\n  undefined_x\n}\");");
    let toks = lex(&src, "t.wll").expect("the interpolation must lex");
    assert_eq!(
        span_of_ident(&toks, "undefined_x"),
        (11, 3, 11, 14),
        "the inner identifier sits on the outer line after the interpolation's first line"
    );
}

/// 内层 lexer 自己报的错（`"${@}"`）也必须指向外层坐标。
#[test]
fn a_lexer_error_inside_an_interpolation_is_reported_in_outer_coordinates() {
    let src = source_with_interp_on_line_10("PRINT(\"${@}\");");
    let err = lex(&src, "t.wll").expect_err("`@` is an illegal character");
    assert_eq!(err.diagnostic().code.as_str(), "E0001");
    assert_eq!(
        loc_of!(err),
        (10, 10),
        "the inner lexer's error must be reported on the outer line/column"
    );
}

/// 反向守卫：**非插值**路径的 span 不得被平移逻辑污染。
#[test]
fn tokens_outside_an_interpolation_keep_their_own_coordinates() {
    let src = source_with_interp_on_line_10("PRINT(1);");
    let toks = lex(&src, "t.wll").expect("the program must lex");
    assert_eq!(span_of_ident(&toks, "PRINT"), (10, 1, 10, 6));
    let ints: Vec<_> = toks
        .iter()
        .filter_map(|t| match t.kind {
            TokenKind::Integer(v) => Some((t.span, v)),
            _ => None,
        })
        .collect();
    assert_eq!(
        ints.last().copied(),
        Some(((10, 7, 10, 8), 1)),
        "the integer on line 10 must not be shifted"
    );
}

// ── 例 7 · 回归守卫：普通多行程序的行号不变 ─────────────────────

/// LF 文件的行号**一字不变**（普通路径没被本次改动碰到）。
#[test]
fn a_plain_multiline_program_keeps_its_line_numbers() {
    let src = "LET(a, 1);\nLET(b, 2);\nPRINT(a);\n";
    let toks = lex(src, "t.wll").expect("the program must lex");
    assert_eq!(span_of_ident(&toks, "a"), (1, 5, 1, 6));
    assert_eq!(span_of_ident(&toks, "b"), (2, 5, 2, 6));
    assert_eq!(span_of_ident(&toks, "PRINT"), (3, 1, 3, 6));
}

/// CRLF 文件的行号**一字不变**（CRLF 只进位一次 ⇒ 不整体偏移）。
#[test]
fn a_crlf_multiline_program_keeps_its_line_numbers() {
    let src = "LET(a, 1);\r\nLET(b, 2);\r\nPRINT(a);\r\n";
    let toks = lex(src, "t.wll").expect("the program must lex");
    assert_eq!(span_of_ident(&toks, "a"), (1, 5, 1, 6));
    assert_eq!(span_of_ident(&toks, "b"), (2, 5, 2, 6));
    assert_eq!(span_of_ident(&toks, "PRINT"), (3, 1, 3, 6));
}
