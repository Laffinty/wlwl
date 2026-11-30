//! Phase E2 formatter tests (plan §5.10).
//!
//! The centerpiece is `fmt_idempotent_over_100_fixtures`: 100+
//! programs (handwritten per-§16.3-rule fixtures + combinatorial
//! fold-boundary generators) must satisfy
//! `fmt(fmt(x)) == fmt(x)` and preserve the span-stripped AST.

use wlwl_formatter::format;
use wlwl_parser::parse;

fn fmt_src(src: &str) -> String {
    format(&parse(src, "t.wll").expect("parse failed"))
}

/// fmt(fmt(x)) == fmt(x) for source text (the plan §5.10 contract).
fn assert_idempotent(src: &str) {
    let once = fmt_src(src);
    let twice = format(&parse(&once, "t.wll").expect("re-parse of fmt output failed"));
    assert_eq!(once, twice, "not idempotent for source:\n{}", src);
}

/// Stronger property: the span-stripped AST of the formatted output
/// equals the span-stripped AST of the input, i.e. fmt never changes
/// semantics.
fn assert_semantics_preserved(src: &str) {
    let strip = |text: &str| -> serde_json::Value {
        let mut v = serde_json::to_value(parse(text, "t.wll").expect("parse failed")).unwrap();
        strip_spans(&mut v);
        v
    };
    let once = fmt_src(src);
    assert_eq!(strip(src), strip(&once), "semantics changed for:\n{}", src);
}

fn strip_spans(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(map) => {
            // Spans appear both under the named key `span` and as
            // positional variant payloads; recognize them by shape.
            if map.len() == 5
                && map.contains_key("file")
                && map.contains_key("line_start")
                && map.contains_key("col_start")
                && map.contains_key("line_end")
                && map.contains_key("col_end")
            {
                *v = serde_json::Value::Null;
                return;
            }
            for (_, child) in map.iter_mut() {
                strip_spans(child);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                strip_spans(item);
            }
        }
        _ => {}
    }
}

// ── rule-by-rule unit tests (spec §16.3) ────────────────────────────

#[test]
fn rule1_indent_4_spaces_no_tabs() {
    let out = fmt_src("LET(f, FUN((x),\n\t\tIF(==(x, 1), LET(y, 2); y, 0)\n));");
    assert!(!out.contains('\t'), "tabs must be normalized: {}", out);
    for line in out.lines() {
        let indent = line.len() - line.trim_start().len();
        assert_eq!(indent % 4, 0, "indent not multiple of 4: {:?}", line);
    }
}

#[test]
fn rule3_statements_semicolons_last_expr_none() {
    let out = fmt_src("LET(x, 1); PRINT(x);");
    assert_eq!(out, "LET(x, 1);\nPRINT(x)\n");
}

#[test]
fn rule3_semicolon_required_between_statements_in_block() {
    // A multi-statement block has no inline form, so the IF folds;
    // the block's statements sit at the folded-arg indent (+8).
    let out = fmt_src("IF(TRUE, LET(x, 1); LET(y, 2), 0);");
    assert_eq!(
        out,
        "IF(\n        TRUE,\n        LET(x, 1);\n        LET(y, 2),\n        0\n)\n"
    );
}

#[test]
fn rule6_whitespace_normalized() {
    // `( x ,1 )` spacing is normalized by rebuilding from the AST.
    let out = fmt_src("LET( x ,1 );PRINT( x );");
    assert_eq!(out, "LET(x, 1);\nPRINT(x)\n");
}

#[test]
fn rule8_import_export_one_per_line() {
    let out = fmt_src("IMPORT(\"m\", [\"a\", \"b\"]); IMPORT(\"n\", [\"c\"]); EXPORT([\"a\"]);");
    assert_eq!(
        out,
        "IMPORT(\"m\", [\"a\", \"b\"]);\nIMPORT(\"n\", [\"c\"]);\nEXPORT([\"a\"])\n"
    );
}

#[test]
fn rule8_import_alias_uses_kv_form() {
    let out = fmt_src("IMPORT(\"m\", [\"add\": \"math_add\"]);");
    assert_eq!(out, "IMPORT(\"m\", [\"add\": \"math_add\"])\n");
}

#[test]
fn rule9_class_members_fold_one_per_line() {
    let out = fmt_src("CLASS(\"Rect\", NULL, [\"x\", \"y\", \"area\"]);");
    assert_eq!(
        out,
        "CLASS(\"Rect\", NULL, [\n    \"x\",\n    \"y\",\n    \"area\"\n])\n"
    );
}

#[test]
fn rule10_empty_collections() {
    // `DICT()` / `ARRAY()` as source parse as zero-arg calls and are
    // canonical already; the AST-level rule is covered by the empty
    // Array test below.
    let out = fmt_src("LET(a, ARRAY()); LET(d, DICT());");
    assert_eq!(out, "LET(a, ARRAY());\nLET(d, DICT())\n");
}

#[test]
fn rule10_empty_array_ast_renders_array_call() {
    // An empty `[]` in source parses to Expr::Array with no items;
    // the canonical rebuild renders it as `ARRAY()` (§16.3 rule 10,
    // §4.5 decision). Note this is a text-level canonicalization: the
    // re-parsed AST is a zero-arg `ARRAY()` call, so the
    // semantics-preservation property does not apply here.
    let out = fmt_src("LET(a, []);");
    assert_eq!(out, "LET(a, ARRAY())\n");
    assert_idempotent("LET(a, []);");
}

#[test]
fn rule2_long_call_folds_one_arg_per_line_plus8() {
    // > 100 chars when inline: must fold, args at +8, no trailing comma.
    let out = fmt_src(
        "CALL_SOME_FUNCTION_WITH_A_VERY_LONG_NAME(argument_number_one, argument_number_two, argument_number_three);",
    );
    let first = out.lines().next().unwrap();
    assert_eq!(first, "CALL_SOME_FUNCTION_WITH_A_VERY_LONG_NAME(");
    for line in out.lines().skip(1) {
        let indent = line.len() - line.trim_start().len();
        if line.starts_with(')') {
            assert_eq!(indent, 0, "closing paren at column 0: {:?}", line);
        } else {
            assert_eq!(indent, 8, "folded arg at +8: {:?}", line);
        }
    }
    assert!(!out.contains(",\n)"), "no trailing comma: {}", out);
}

#[test]
fn rule2_short_call_stays_inline() {
    let out = fmt_src("PRINT(1, 2, 3);");
    assert_eq!(out, "PRINT(1, 2, 3)\n");
}

#[test]
fn rule5_string_escapes_round_trip() {
    let src = "LET(s, \"a\\\"b\\\\c\\nd\\te\\rf\\0g 中文\");";
    let out = fmt_src(src);
    assert_eq!(out, "LET(s, \"a\\\"b\\\\c\\nd\\te\\rf\\0g 中文\")\n");
    assert_semantics_preserved(src);
}

#[test]
fn float_one_point_zero_stays_float() {
    let out = fmt_src("LET(x, 1.0);");
    assert_eq!(out, "LET(x, 1.0)\n");
    assert_semantics_preserved("LET(x, 1.0);");
}

#[test]
fn type_annotation_canonical_bracket_form() {
    let out = fmt_src("LET(f, FUN((x: integer): ARRAY[INTEGER], x));");
    assert_eq!(out, "LET(f, FUN((x: integer): ARRAY[INTEGER], x))\n");
}

#[test]
fn fun_param_forms_render() {
    let out = fmt_src("LET(f, FUN((a: INTEGER, b = 5, *rest), a));");
    assert_eq!(out, "LET(f, FUN((a: INTEGER, b = 5, *rest), a))\n");
}

#[test]
fn named_fun_renders() {
    let out = fmt_src("LET(f, FUN(double(x), *(x, 2)));");
    assert_eq!(out, "LET(f, FUN(double(x), *(x, 2)))\n");
}

#[test]
fn match_renders_with_explicit_default() {
    let out = fmt_src("MATCH(x, [[1, \"one\"], [OK(v), v]], NULL);");
    assert!(out.starts_with("MATCH("), "got: {}", out);
    assert!(out.contains("\"one\""), "got: {}", out);
    assert_semantics_preserved("MATCH(x, [[1, \"one\"], [OK(v), v]], NULL);");
}

#[test]
fn destructuring_let_renders() {
    let out = fmt_src("LET([a, b, *rest], arr); LET([\"k\": v], d);");
    assert_eq!(out, "LET([a, b, *rest], arr);\nLET([\"k\": v], d)\n");
}

#[test]
fn control_flow_renders() {
    let out = fmt_src("WHILE(TRUE, BREAK()); FOR(i, items, PRINT(i)); RETURN();");
    assert_eq!(
        out,
        "WHILE(TRUE, BREAK());\nFOR(i, items, PRINT(i));\nRETURN()\n"
    );
}

#[test]
fn unary_minus_desugar_reparses() {
    assert_semantics_preserved("LET(a, -1); LET(b, !TRUE);");
    let out = fmt_src("LET(a, -x);");
    // `-x` desugars to the binary-minus call at parse time; the
    // canonical rebuild prints the desugared form, which parses back
    // to the same AST.
    assert_eq!(out, "LET(a, -(0, x))\n");
}

#[test]
fn result_ctors_render() {
    let src = "OR_DIE(PARSE(\"{}\"), DICT()); IS_OK(OK(1)); IS_ERR(ERR(2)); TRY(PANIC(3));";
    assert_semantics_preserved(src);
    let out = fmt_src(src);
    assert!(out.starts_with("OR_DIE("), "got: {}", out);
}

#[test]
fn empty_program_formats_to_empty() {
    assert_eq!(fmt_src(""), "");
    assert_eq!(fmt_src("// just a comment\n"), "");
}

#[test]
fn comments_are_dropped_known_limitation() {
    // Deviations P4-E2-001: the AST carries no comment nodes, so the
    // canonical rebuild drops them. This test pins that behavior so
    // a future comment-preserving change is deliberate.
    let out = fmt_src("// header\nLET(x, 1); // trailing\n");
    assert_eq!(out, "LET(x, 1)\n");
}

// ── idempotency over 100+ fixtures (plan §5.10) ─────────────────────

/// Handwritten fixtures covering every §16.3 rule and every AST node
/// kind.
fn handwritten_fixtures() -> Vec<&'static str> {
    vec![
        "PRINT(1);",
        "LET(x, 1);",
        "LET(x, 1); PRINT(x);",
        "LET(x, 1.0);",
        "LET(x, 1.5);",
        "LET(s, \"hello 世界\");",
        "LET(s, \"tab\\tnewline\\nquote\\\"backslash\\\\\");",
        "LET(b, TRUE);",
        "LET(n, NULL);",
        "LET(a, [1, 2, 3]);",
        "LET(a, ARRAY());",
        "LET(d, [\"a\": 1, \"b\": 2]);",
        "LET(d, DICT());",
        "LET(nested, [[1, 2], [\"k\": [3, 4]]]);",
        "LET(v, x);",
        "LET(sum, +(1, 2));",
        "LET(eq, ==(1, 2));",
        "LET(lt, <=(1, 2));",
        "LET(and, &&(TRUE, FALSE));",
        "LET(neq, !=(1, 2));",
        "LET(mod, %(7, 3));",
        "LET(div, /(7, 3));",
        "LET(neg, -(0, 5));",
        "LET(not, !(TRUE));",
        "IF(TRUE, 1, 2);",
        "IF(FALSE, 1);",
        "IF(==(1, 1),\n    LET(x, 1);\n    PRINT(x),\n    PRINT(\"no\")\n);",
        "WHILE(FALSE, BREAK());",
        "WHILE(TRUE,\n    LET(x, 1);\n    IF(x, BREAK(), CONTINUE())\n);",
        "FOR(i, [1, 2, 3], PRINT(i));",
        "FOR(i, items,\n    LET(square, *(i, i));\n    PRINT(square)\n);",
        "RETURN(1);",
        "RETURN();",
        "BREAK();",
        "CONTINUE();",
        "LET(f, FUN((x), x));",
        "LET(f, FUN((a, b), +(a, b)));",
        "LET(f, FUN((a: INTEGER, b: STRING), a));",
        "LET(f, FUN(double(x), *(x, 2)));",
        "LET(f, FUN((x): INTEGER, x));",
        "LET(f, FUN((a = 1, *rest), a));",
        "LET(f, FUN((x),\n    LET(y, *(x, 2));\n    y\n));",
        "LET(f, FUN((x),\n    LET(y, *(x, 2));\n    IF(>(y, 10),\n        PRINT(\"big\");\n        y,\n        y\n)\n));",
        "OK(1);",
        "ERR(\"boom\");",
        "PANIC(\"bad\");",
        "TRY(OK(1));",
        "IS_OK(OK(1));",
        "IS_ERR(ERR(2));",
        "OR_DIE(OK(1), 0);",
        "MATCH(x, [[1, \"one\"]], NULL);",
        "MATCH(x, [[1, \"one\"], [_, \"other\"]], \"default\");",
        "MATCH(v,\n    [[OK(x), x], [ERR(e), e]],\n    NULL\n);",
        "LET([a, b], arr);",
        "LET([a, *rest], arr);",
        "LET([\"k\": v], dict);",
        "LET(_, 1);",
        "IMPORT(\"./math\", [\"add\"]);",
        "IMPORT(\"wlwl:std.io\", [\"PRINT\"]);",
        "IMPORT(\"m\", [\"add\": \"math_add\", \"PI\"]);",
        "EXPORT([\"add\", \"PI\"]);",
        "CLASS(\"Rect\", NULL, [\"x\", \"y\"]);",
        "CLASS(\"Square\", \"Rect\", [\"side\"]);",
        "LET(c, CALL(f, 1, 2));",
        "LET(g, INDEX_GET(arr, 0));",
        "LET(r, RANGE(1, 10, 2));",
        "LET(f2, FORMAT(\"{} and {}\", 1, 2));",
        "LET(big, 9223372036854775807);",
        "LET(deep, FUN((x), FUN((y), +(x, y))));",
        "LET(apply, CALL(FUN((f, v), CALL(f, v)), FUN((x), x), 42));",
        "IF(TRUE, IF(FALSE, 1, 2), 3);",
        "LET(chain, INDEX_GET(INDEX_GET(matrix, 0), 1));",
        "LET(mix, [1, \"two\", [3], [\"four\": 5], NULL, TRUE]);",
        "LET(closure, FUN((), 42));",
        "LET(ann, FUN((a: INTEGER, b: ARRAY[STRING], c: DICT[STRING, INTEGER]), a));",
        "LET(un, UNWRAP(OR_DIE(PARSE(\"[1,2]\"), ARRAY())));",
        // [SR-004] 插值用例。审计指出「formatter 的 100+ fixtures **无一条**
        // 插值用例」⇒ 插值路径压根没被覆盖到,于是「插值体含多语句块 ⇒ 空
        // `${}`」这条缺陷从 CI 漏了过去。这里补三条:一条单表达式插值(既有
        // 行为),两条**含多语句块**的插值(缺陷形态)。
        r#"PRINT("${name}");"#,
        r#"PRINT("${(PRINT(1); 2)}");"#,
        r#"PRINT("${[(PRINT(1); 2)]}");"#,
    ]
}

/// Generated fixtures: combinatorial call shapes that stress the
/// fold boundary (inline vs folded, nested chains, block sizes).
fn generated_fixtures() -> Vec<String> {
    let mut out = Vec::new();
    for nargs in 1..=6usize {
        for pad in 0..=12usize {
            let name = format!("FN{}_{}", nargs, "x".repeat(pad));
            let args: Vec<String> = (0..nargs)
                .map(|i| format!("argument_value_{}", i))
                .collect();
            out.push(format!("{}({});", name, args.join(", ")));
            let mut nested = "1".to_string();
            for _ in 0..nargs {
                nested = format!("WRAP({})", nested);
            }
            out.push(format!("LET(n, {});", nested));
        }
    }
    for nstmt in 1..=5usize {
        let body: Vec<String> = (0..nstmt).map(|i| format!("LET(v{}, {})", i, i)).collect();
        out.push(format!("IF(TRUE, {}, PRINT(\"done\"));", body.join("; ")));
        out.push(format!("LET(f, FUN((x), {}));", body.join("; ")));
    }
    out
}

#[test]
fn fmt_idempotent_over_100_fixtures() {
    let mut total = 0usize;
    for src in handwritten_fixtures() {
        assert_idempotent(src);
        assert_semantics_preserved(src);
        total += 1;
    }
    for src in generated_fixtures() {
        assert_idempotent(&src);
        total += 1;
    }
    assert!(
        total >= 100,
        "fixture count must reach 100 (plan §5.10), got {}",
        total
    );
}

#[test]
fn fmt_output_always_reparses() {
    for src in handwritten_fixtures() {
        let once = fmt_src(src);
        parse(&once, "t.wll").expect("fmt output must be valid WLWL source");
    }
}

#[test]
fn fmt_examples_dir_files_idempotent() {
    // The repo's own example programs must be idempotent too.
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).expect("examples dir") {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("wll") {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        assert_idempotent(&src);
        checked += 1;
    }
    assert!(checked >= 3, "expected to check several examples");
}

// v0.6 §A.3 + Appendix B per-feature formatter idempotency. The
// canonical-form contract must hold for every new AST shape the v0.6
// spec introduced: `LET MUT`, `Literal::Interpolated`, `\$` escapes,
// and adjacent interpolations.
#[test]
fn fmt_let_mut_idempotent() {
    assert_idempotent("LET MUT(counter, 0);");
    assert_idempotent("LET MUT(counter, 0); SET(counter, +(counter, 1));");
    assert_idempotent("LET MUT(x: INTEGER, 0);");
    assert_idempotent(
        "LET MUT(counter, 0); LET(step, FUN((), (SET(counter, +(counter, 1)); counter)));",
    );
}

#[test]
fn fmt_interpolated_string_idempotent() {
    assert_idempotent(r#"LET(name, "WLWL"); PRINT("hi ${name}!");"#);
    assert_idempotent(r#"PRINT("${a}, ${b}, ${c}");"#);
    assert_idempotent(r#"PRINT("counter=${1}${2}!");"#);
    assert_idempotent(r#"PRINT("leading text and ${only}");"#);
    assert_idempotent(r#"PRINT("trailing text after ${only}");"#);
    assert_idempotent(r#"PRINT("multi \${escape} literal");"#);
    assert_idempotent(r#"PRINT("a${1}b${2}c${3}d");"#);
}

#[test]
fn fmt_string_subscript_idempotent() {
    assert_idempotent(r#"LET(s, "Hello"); PRINT(s[0]); PRINT(s[-1]);"#);
}

/// [REVIEW P0-1] 折叠(多行)路径的 `MATCH` 不得补写省略掉的 default 臂。
///
/// 缺陷不是"输出不好看":parser 在省略 default 臂时会物化一个 `NULL`
/// 字面量并置 `default_synthetic = true`,而 spec §7.4 的 `E0116` **只
/// 在「缺构造子且 default 被省略」时**才报。v0.10 的 inline 路径尊重这个
/// 标志,折叠路径不尊重 —— 于是同一条 AST 有两种 canonical 形态,短的
/// 省略 `NULL`,长的写出 `NULL`。跑一次 `wlwl fmt`,源码里就多了一个作者
/// 没写过的兜底臂,`E0116` 随之静默失效。
#[test]
fn a_folded_match_without_a_default_arm_never_gains_a_null_default() {
    let src = r#"LET(n, 2);
PRINT(MATCH(n, [
  [0, "zero-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"],
  [1, "one-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"],
  [_, "many-cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"]
]));
"#;
    let out = fmt_src(src);
    assert!(
        out.lines().count() > 1,
        "this fixture must actually take the folded path, got:\n{}",
        out
    );
    assert!(
        !out.contains("NULL"),
        "the folded MATCH path must not materialize the omitted default arm:\n{}",
        out
    );
    assert_idempotent(src);
}

/// [REVIEW P0-1] 对照组:作者**显式**写了 default 臂时,折叠路径必须保留它。
///
/// 少了这条,上面的修复就可能退化成"折叠时永远不渲染 default"。
#[test]
fn a_folded_match_with_an_explicit_default_arm_keeps_it() {
    let src = r#"LET(n, 2);
PRINT(MATCH(n, [
  [0, "zero-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"],
  [1, "one-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"],
  [_, "many-cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"]
], "fallback-long-dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd"));
"#;
    let out = fmt_src(src);
    assert!(
        out.lines().count() > 1,
        "this fixture must actually take the folded path, got:\n{}",
        out
    );
    assert!(
        out.contains("fallback-long-"),
        "an explicitly written default arm must survive the fold:\n{}",
        out
    );
    assert_idempotent(src);
}

// ── [SR-004] 插值体含多语句块 ────────────────────────────────────────
//
// 缺陷形态:`PRINT("${(PRINT(1); 2)}")` 是**合法程序** —— §1.8 说插值体按
// **完整表达式语法**求值,附录 A.2 的 `Primary` 含 `"(" Block ")"` ⇒ 插值体
// 里可以放多语句块 `(a; b)`。
//
// 旧渲染(`render_inline` 对多语句块返回 `None` ⇒ `unwrap_or_default()`)
// 写出的是**空** `${}` ⇒
//
// | 步骤 | 旧行为 |
// |---|---|
// | `run` | 正常(先打 `1`,再打 `2`) |
// | `fmt` | `PRINT("${}")` —— **带副作用的表达式被静默丢掉** |
// | `fmt` 二次 | `PRINT("")` ⇒ **一次 fmt 与二次 fmt 不等**(幂等被破) |
// | `fmt --check` 跑自己的产物 | `W0053` 偏离 ⇒ 该程序**没有唯一规范形式** |
//
// 修法:插值槽用**单行括号块** `(a; b)`。单行是硬要求 —— §1.8:字符串字面量里
// 的裸 LF 是 `E0002`;括号是硬要求 —— `(a; b)` 解析回同一个块(附录 A.2),
// 而块的**值是最后一个表达式**的值 ⇒ 语义等价。

/// [SR-004] 插值体含多语句块 ⇒ 产物**不是** `${}`,且**可再解析**。
#[test]
fn sr_004_interpolation_with_a_multi_statement_block_is_never_dropped() {
    let src = r#"PRINT("${(PRINT(1); 2)}");"#;
    let out = fmt_src(src);
    assert!(
        !out.contains("${}"),
        "the interpolated expression must not be dropped:\n{}",
        out
    );
    // 产物必须可再解析 —— 否则 `wlwl fmt --check` 永远判偏离。
    parse(&out, "t.wll").expect("fmt output must be valid WLWL source");
    // 幂等:一次 fmt 与二次 fmt 必须相等(缺陷形态下它们是 `PRINT("${}")` 与
    // `PRINT("")`)。
    assert_idempotent(src);
    // 语义等价:产物的 AST 与原文一致(丢表达式会让这里红)。
    assert_semantics_preserved(src);
}

/// [SR-004] 插值体含多语句块 ⇒ **副作用可见**:`PRINT(1)` 必须留在产物里。
#[test]
fn sr_004_interpolation_keeps_the_side_effect_of_the_block() {
    let out = fmt_src(r#"PRINT("${(PRINT(1); 2)}");"#);
    assert!(
        out.contains("PRINT(1)"),
        "the side effect must survive the round trip:\n{}",
        out
    );
    assert!(
        out.contains("2"),
        "the block's value (the last expression) must survive too:\n{}",
        out
    );
}

/// [SR-004] 最终渲染形态:单行括号块。
#[test]
fn sr_004_multi_statement_block_interpolation_renders_the_parenthesized_form() {
    let out = fmt_src(r#"PRINT("${(PRINT(1); 2)}");"#);
    assert_eq!(out, "PRINT(\"${(PRINT(1); 2)}\")\n");
    // 单行:§1.8 的裸 LF 在字符串字面量里是 E0002。
    assert_eq!(
        out.lines().count(),
        1,
        "the interpolation must stay on one line:\n{}",
        out
    );
}

/// [SR-004] 单表达式插值的既有行为**一字不变**。
///
/// 修法只动「多语句块」这一条路径;单表达式插值(含相邻插值)的产物必须与
/// 修之前逐字节相同。
#[test]
fn sr_004_single_expression_interpolation_is_byte_for_byte_unchanged() {
    assert_eq!(fmt_src(r#"PRINT("${name}");"#), "PRINT(\"${name}\")\n");
    assert_eq!(
        fmt_src(r#"PRINT("hi ${name}!");"#),
        "PRINT(\"hi ${name}!\")\n"
    );
    assert_eq!(
        fmt_src(r#"PRINT("counter=${1}${2}!");"#),
        "PRINT(\"counter=${1}${2}!\")\n"
    );
}

/// 插值文本里的 `\$`(字面量 `$`)必须**保住**。
///
/// 缺陷形态(与 SR-004 同族,同一处渲染路径):`PRINT("multi \${escape}
/// literal")` 是**普通字符串**而不是插值 —— `\$` 里的 `$` 不开启插值
/// (§1.8 的 `\$` 转义就是给字面量 `$` 用的)。旧渲染的 `quote()` 不转义
/// `$` ⇒ 产物是 `PRINT("multi ${escape} literal")` ⇒ 再解析时 `${escape}`
/// 变成了**插值** ⇒ 程序的意思变了(跑产物即 `E0020`: undefined name
/// `escape`)。这条修法只动 `quote()` 的转义表,插值槽的渲染**一字未动**。
#[test]
fn sr_004_escaped_dollar_in_a_plain_string_survives_the_round_trip() {
    let src = r#"PRINT("multi \${escape} literal");"#;
    let out = fmt_src(src);
    assert_eq!(out, "PRINT(\"multi \\${escape} literal\")\n");
    // 产物再解析出来的 AST 必须与原文一致(仍是**普通字符串**,不是插值)。
    assert_semantics_preserved(src);
    assert_idempotent(src);
}

/// [SR-004] 多语句块在**表达式位置**必须自带括号。
///
/// 同族缺陷:块在实参 / `LET` 的值 / 数组元素位置上,括号由**块自己**提供 ——
/// 丢掉括号,`F(a;\nb)` 就不是合法源码(`E0011`)⇒ 产物不可再解析 ⇒ 程序
/// 没有规范形式。
#[test]
fn sr_004_multi_statement_block_in_an_expression_position_keeps_its_parens() {
    for src in [
        "F((PRINT(1); 2));",
        "LET(a, (PRINT(1); 2));",
        "LET(a, [(PRINT(1); 2)]);",
        "OK((PRINT(1); 2));",
        "RETURN((PRINT(1); 2));",
        "MATCH(x, [[1, (PRINT(1); 2)]], NULL);",
        "LET(d, [\"k\": (PRINT(1); 2)]);",
    ] {
        let out = fmt_src(src);
        assert!(
            out.contains("(PRINT(1); 2)"),
            "[{}] the block must keep its parentheses:\n{}",
            src,
            out
        );
        parse(&out, "t.wll")
            .unwrap_or_else(|e| panic!("[{}] fmt output does not parse: {e:?}\n{}", src, out));
        assert_idempotent(src);
        assert_semantics_preserved(src);
    }
}

/// [SR-004] 多语句块在**分支位置**(`IF` 分支 / `WHILE` 循环体 / `FUN` 函数体)
/// 的括号由**外层语法**提供 ⇒ 仍然按 §16.3 rule 7 一条语句一行 —— 既有规范
/// 形式**不变**。
#[test]
fn sr_004_multi_statement_block_in_a_branch_position_stays_multi_line() {
    let out = fmt_src("IF(TRUE, (PRINT(1); 2), 0);");
    assert_eq!(
        out,
        "IF(\n        TRUE,\n        PRINT(1);\n        2,\n        0\n)\n"
    );
    assert_idempotent("IF(TRUE, (PRINT(1); 2), 0);");
}

/// [SR-004] 多语句块出现在**各种位置**时,规范形式都必须存在。
///
/// 契约有三条,缺一条就有一个变体没人验:
///   ① 产物可再解析(否则 `wlwl fmt --check` 永远判偏离);
///   ② 幂等(`fmt(fmt(x)) == fmt(x)`);
///   ③ 语义等价(产物的 AST 与原文一致)。
#[test]
fn sr_004_every_block_position_has_a_canonical_form() {
    let cases: &[&str] = &[
        // 表达式位置:块自带括号。
        "F((PRINT(1); 2));",
        "LET(a, (PRINT(1); 2));",
        "LET(a, [(PRINT(1); 2)]);",
        "LET(d, [\"k\": (PRINT(1); 2)]);",
        "OK((PRINT(1); 2));",
        "ERR((PRINT(1); 2));",
        "PANIC((PRINT(1); 2));",
        "TRY((PRINT(1); 2));",
        "IS_OK((PRINT(1); 2));",
        "IS_ERR((PRINT(1); 2));",
        "OR_DIE((PRINT(1); 2), 0);",
        "RETURN((PRINT(1); 2));",
        "MATCH(x, [[1, (PRINT(1); 2)]], NULL);",
        // 分支位置:括号由外层语法提供,块跨行。
        "IF(TRUE, (PRINT(1); 2), 0);",
        "IF(TRUE, 0, (PRINT(1); 2));",
        "WHILE(TRUE, (PRINT(1); 2));",
        "FOR(i, [1], (PRINT(1); 2));",
        "LET(f, FUN((x), (PRINT(1); 2)));",
        // 块里的块(块语句也要自带括号)。
        "IF(TRUE, ((PRINT(1); 2); 3), 0);",
        "WHILE(TRUE, ((PRINT(1); 2); 3));",
        "LET(f, FUN((x), ((PRINT(1); 2); 3)));",
        "MATCH(x, [[1, ((PRINT(1); 2); 3)]], NULL);",
        // 插值槽:必须单行(§1.8:裸 LF 是 E0002)。
        r#"PRINT("${(PRINT(1); 2)}");"#,
        r#"PRINT("${[(PRINT(1); 2)]}");"#,
        r#"PRINT("${IF(TRUE, (PRINT(1); 2), 0)}");"#,
        r#"PRINT("${F((PRINT(1); 2))}");"#,
        r#"PRINT("${MATCH(x, [[1, (PRINT(1); 2)]], NULL)}");"#,
        r#"PRINT("${LET(a, (PRINT(1); 2))}");"#,
    ];
    for src in cases {
        let out = fmt_src(src);
        parse(&out, "t.wll")
            .unwrap_or_else(|e| panic!("[{}] fmt output does not parse: {e:?}\n{}", src, out));
        assert_idempotent(src);
        assert_semantics_preserved(src);
    }
}

// ── [v0.10.1 / R10-020] 类型标注的 fmt 往返 ────────────────────────────
//
// v0.10 的 `fmt_idempotent_over_100_fixtures` 覆盖了 100 多份程序,但**没有
// 一份带「解析器兜底吸收」形态的类型标注**,于是「`wlwl fmt` 产出不可重解析
// 源码」这件事从 CI 漏了过去。
//
// 契约很硬:**凡是能 parse 出来的 `TypeExpr`,都必须能被 fmt 写回去并再次
// parse 成功**。下面每条对应一种形态,少一条就有一个变体没人验。

/// [R10-020] fmt 的输出必须能被 parse 回去 —— 类型标注每种形态各一条。
#[test]
fn r10_020_every_type_expr_shape_survives_a_fmt_round_trip() {
    let cases: &[(&str, &str)] = &[
        // Ident
        ("裸标识符", "LET(x: INTEGER, 1);"),
        // Array
        ("ARRAY 单层", "LET(x: ARRAY[INTEGER], [1, 2]);"),
        ("ARRAY 嵌套", "LET(x: ARRAY[ARRAY[INTEGER]], [[1]]);"),
        // Generic with args
        ("DICT[k, v]", r#"LET(x: DICT[STRING, INTEGER], ["k": 1]);"#),
        ("OPTION[T]", "LET(x: OPTION[INTEGER], OK(1));"),
        ("RESULT[T, E]", r#"LET(x: RESULT[INTEGER, STRING], OK(1));"#),
        // Bounded
        ("T: Comparable", "LET(x: T: Comparable, 1);"),
        // 下面两条是 R10-020 的正主:解析器把 `DICT<STRING>` 收成
        // `Generic { name: "< STRING >", args: [] }`,旧渲染无条件输出
        // `name[]` → `< STRING >[]`,再 parse 直接 E0010。
        (
            "尖括号(兜底成空 args Generic)",
            r#"LET(d: DICT<STRING>, 1);"#,
        ),
        (
            "箭头(兜底成空 args Generic)",
            "LET(f: FUN(INTEGER) -> STRING, 1);",
        ),
        ("裸 DICT(不透明具名类型)", r#"LET(d: DICT, ["k": 1]);"#),
    ];
    for (label, src) in cases {
        let out = format(
            &parse(src, "t.wll")
                .unwrap_or_else(|e| panic!("[{label}] fixture must parse first: {e:?}")),
        );
        if let Err(e) = parse(&out, "t.wll") {
            panic!(
                "[{label}] `wlwl fmt` produced source that no longer parses: {e:?}\n\
                 input : {src}\noutput: {out}"
            );
        }
        // 往返不止要「能 parse」,还要稳定。
        let twice = format(&parse(&out, "t.wll").expect("re-parse of fmt output failed"));
        assert_eq!(out, twice, "[{label}] fmt is not idempotent");
    }
}

/// [R10-020] 空 `args` 的 Generic 按 `Named` 形态渲染,不留悬空的 `[]`。
///
/// 这条把「为什么」钉住,免得将来有人觉得「多个方括号更统一」又加回去。
#[test]
fn r10_020_empty_generic_args_render_without_brackets() {
    let out = fmt_src(r#"LET(d: DICT<STRING>, 1); PRINT(d);"#);
    assert!(
        !out.contains("[]"),
        "an empty-args Generic must not render a dangling `[]`:\n{out}"
    );
    // 兜底吸收保留的是原始 token 文本,所以 `STRING` 仍在。
    assert!(
        out.contains("STRING"),
        "the absorbed name text must survive:\n{out}"
    );
}
