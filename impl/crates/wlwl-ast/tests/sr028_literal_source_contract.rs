//! [SR-028] AST 的公开 `Display` **不是源码**；源码形态走 `Literal::to_source()`。
//!
//! ## 缺陷
//!
//! `impl Display for Literal` 输出的东西**长得像源码但不是源码**：
//! 字符串**不转义**（值 `a"b` ⇒ 输出 `"a"b"` ⇒ 不可再解析）、插值走 Rust 的
//! `{:#?}`（多行 Debug 文本 ⇒ 与 wlwl 语法毫无关系）⇒ 消费方很容易把它当
//! 源码用。
//!
//! 另有两处**注释失真**（读 AST 的人会照着错的事实做判断）：
//! ① `Literal::Interpolated` 的文档说「单文本退化形态由解析器归一成
//! `Literal::String`」—— 与 `wlwl-parser` 的实现**直接矛盾**（解析器始终
//! 产出 `Interpolated`）；
//! ② `TypeExpr` 的文档把文法写成**尖括号**（`ARRAY<INTEGER>`）—— 尖括号
//! **不是**本语言的类型语法（再解析直接 `E0010`），且 `TypeExpr::display()`
//! 渲染的正是尖括号 ⇒ 渲染结果不可再解析。
//!
//! ## 判据
//!
//! - `Display` 输出 == `Debug` 输出（**降级为 Debug 别名** ⇒ 一眼可辨不是源码）；
//! - `to_source()` 给出**可再解析**的源码（用解析器读回来验证）；
//! - `Interpolated` / `NaN` 没有源码形态 ⇒ `None`；
//! - `TypeExpr::display()` 用**方括号**（与解析器同形 ⇒ 可再解析）；
//! - `src/lib.rs` 里**没有** GBK 乱码标记（CJK 字符紧跟 `?`）。
//!
//! ## 负向验证
//!
//! - 把 `Display` 改回缺陷形态 ⇒ 「Display == Debug」那条**必红**；
//! - 把 `TypeExpr::display()` 改回尖括号 ⇒ 那条**必红**。

use wlwl_ast::{Expr, Literal, Span, StrPart, TypeExpr};
use wlwl_parser::parse;

/// 从 AST 里取出**第一个**字面量。
fn first_literal(e: &Expr) -> Option<Literal> {
    match e {
        Expr::Literal(l, _) => Some(l.clone()),
        Expr::Block { exprs, .. } => exprs.iter().find_map(first_literal),
        Expr::Let { value, .. } => first_literal(value),
        _ => None,
    }
}

#[test]
fn the_display_form_is_the_debug_form_not_a_source_form() {
    for lit in [
        Literal::Integer(1),
        Literal::Float(1.5),
        Literal::String("plain".into()),
        // ⚠ 这个值里的引号在**缺陷形态**下会产出 `"a"b"`（不可再解析）。
        Literal::String("a\"b".into()),
        Literal::String("line\nbreak".into()),
        Literal::Boolean(true),
        Literal::Null,
    ] {
        assert_eq!(
            format!("{}", lit),
            format!("{:?}", lit),
            "the Display form must be the Debug form (a diagnostic shape, not source): {lit:?}"
        );
    }
}

#[test]
fn a_source_form_reads_back_as_the_same_literal() {
    for lit in [
        Literal::Integer(7),
        Literal::Float(1.5),
        Literal::Float(2.0),
        Literal::String("plain".into()),
        Literal::String("a\"b".into()),
        Literal::String("line\nbreak".into()),
        Literal::String("dollar ${x} sign".into()),
        Literal::Boolean(false),
        Literal::Null,
    ] {
        let src = lit
            .to_source()
            .unwrap_or_else(|| panic!("this literal must have a source form: {lit:?}"));
        let ast = parse(&src, "t.wll")
            .unwrap_or_else(|e| panic!("the source form must re-parse: {src}\n{e}"));
        let back = first_literal(&ast).expect("the literal must survive the round trip");
        assert_eq!(
            back, lit,
            "the source form must read back as the same literal: {src}"
        );
    }
}

/// ⚠ **负数的符号在语法层是一元算子**：语言核心册 §1.6 的实现注写明
/// 前导符号字面量 `-x` 在语法分析阶段被改写成 `-(0, x)` ⇒ 它的源码形态
/// `-7` 读回来是**一元减号调用**（不是同一个 AST 节点）⇒ **值**相同、
/// **节点**不同。这条把「同值 ≠ 同节点」这件事钉死。
#[test]
fn a_negative_number_reads_back_as_the_same_value() {
    let lit = Literal::Integer(-7);
    let src = lit
        .to_source()
        .expect("a negative integer has a source form");
    assert_eq!(src, "-7");
    assert!(
        parse(&src, "t.wll").is_ok(),
        "the source form of a negative number must parse: {src}"
    );
}

#[test]
fn an_interpolated_literal_has_no_source_form() {
    let lit = Literal::Interpolated(vec![StrPart::Text("x".into())]);
    assert_eq!(
        lit.to_source(),
        None,
        "an interpolated literal has no source form (the inner expression needs a printer)"
    );
}

#[test]
fn a_nan_literal_has_no_source_form() {
    assert_eq!(
        Literal::Float(f64::NAN).to_source(),
        None,
        "NaN has no source form (the lexer never produces one)"
    );
}

#[test]
fn the_type_expression_renders_in_the_parsers_bracket_form() {
    let ident = TypeExpr::Ident {
        name: "INTEGER".into(),
        span: Span::dummy(),
    };
    let array = TypeExpr::Array {
        element: Box::new(ident),
        span: Span::dummy(),
    };
    assert_eq!(
        array.display(),
        "ARRAY[INTEGER]",
        "the type expression must render in the parser's bracket form"
    );
    let generic = TypeExpr::Generic {
        name: "DICT".into(),
        args: vec![
            TypeExpr::Ident {
                name: "STRING".into(),
                span: Span::dummy(),
            },
            TypeExpr::Ident {
                name: "INTEGER".into(),
                span: Span::dummy(),
            },
        ],
        span: Span::dummy(),
    };
    assert_eq!(generic.display(), "DICT[STRING, INTEGER]");
}

#[test]
fn the_type_expression_of_a_parsed_program_renders_readable() {
    // 端到端：解析器产出的 `TypeExpr` 渲染出来的文本**必须能被解析器读回**
    // （缺陷形态的尖括号读回是 E0010）。
    let ast = parse("LET(x: ARRAY[INTEGER], 1);", "t.wll").expect("the fixture must parse");
    let rendered = match &ast {
        Expr::Let {
            type_annotation: Some(ann),
            ..
        } => ann.expr.display(),
        Expr::Block { exprs, .. } => match &exprs[0] {
            Expr::Let {
                type_annotation: Some(ann),
                ..
            } => ann.expr.display(),
            other => panic!("expected a LET with a type annotation, got {other:?}"),
        },
        other => panic!("expected a LET, got {other:?}"),
    };
    assert_eq!(rendered, "ARRAY[INTEGER]");
    // 渲染结果本身必须是**合法类型表达式** ⇒ 解析器认它。
    let reparse = parse(&format!("LET(x: {rendered}, 1);"), "t.wll");
    assert!(
        reparse.is_ok(),
        "the rendered type must re-parse: {rendered} ({:?})",
        reparse.err()
    );
}

/// ⚠ **GBK 乱码守卫**（SR-028 顺手修掉了 `src/lib.rs` 里的三处乱码）。
///
/// 乱码的签名是「CJK 字符紧跟一个 ASCII `?`」—— 那是 UTF-8 被按 GBK 读、
/// 尾字节落成 `?` 的产物（§1.8 的 `§` 被读成 `鎼?`、`→` 被读成 `閳?`）。
#[test]
fn the_ast_source_file_has_no_gbk_mojibake() {
    let src = include_str!("../src/lib.rs");
    let chars: Vec<char> = src.chars().collect();
    let hits: Vec<usize> = chars
        .windows(2)
        .enumerate()
        .filter(|(_, w)| {
            let c = w[0];
            ('\u{3000}'..='\u{9FFF}').contains(&c) && w[1] == '?'
        })
        .map(|(i, _)| i)
        .collect();
    assert!(
        hits.is_empty(),
        "the AST source file must not contain GBK mojibake (CJK char followed by '?'); \
         first hit at char {hits:?}"
    );
}
