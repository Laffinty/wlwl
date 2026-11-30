//! WLWL canonical formatter (spec v0.4 §16.3, Phase E2).
//!
//! Strategy: **parse → AST → rebuild** (never text rewriting), so the
//! output is a pure function of the AST and `fmt(fmt(x)) == fmt(x)`
//! holds by construction as long as every rendered form re-parses to
//! the same AST (up to spans). Each rendering choice below cites the
//! §16.3 rule it implements.
//!
//! The 10 canonical rules (§16.3):
//! 1. 4-space indent, no tabs.
//! 2. ≤ 100 columns; over-long calls fold one argument per line at +8.
//! 3. `;` required between statements; no empty statements; the last
//!    expression of a block carries no `;` (§5.3 decision).
//! 4. Commas required between arguments; never a trailing comma.
//! 5. `"` string boundaries; non-ASCII allowed; no string templates.
//! 6. 1 space around operators; none before `,` `;`, one after;
//!    no space padding inside `(` `)`.
//! 7. Multi-statement blocks: one statement per line; last expression
//!    gets no `;`.
//! 8. Every `IMPORT` / `EXPORT` on its own line; never merged.
//! 9. `CLASS(name, parent, [...])` folds members one per line.
//! 10. Empty collections render `ARRAY()` / `DICT()`, never `[]`.
//!
//! Rule 7 applies where the **enclosing syntax supplies the
//! parentheses** — an `IF` / `WHILE` / `FOR` branch, a function body, a
//! `MATCH` clause body. Everywhere else (a call argument, a `LET`
//! value, an array item, an interpolation slot) the block must carry
//! **its own** parentheses, or the output would not parse back:
//! `((a; b); c)` is one statement, `(a; b; c)` is three. Such a block
//! is written on one line as `(a; b)` — one line because a string
//! literal may not contain a raw LF (§1.8: `E0002`), and because a
//! folded block would need its own parentheses to stay a block.
//!
//! Known limitation (deviations P4-E2-001): the AST does not carry
//! comments, so a canonical rebuild drops them. `wlwl fmt` therefore
//! prints to stdout and never writes files in place.

use wlwl_ast::{Expr, FunParam, Literal, Pattern, StrPart, TypeAnnotation, TypeExpr};

/// Maximum line length (§16.3 rule 2).
const MAX_LINE: usize = 100;
/// Indentation unit (§16.3 rule 1).
const INDENT: usize = 4;
/// Extra indent when a call folds one argument per line (§16.3 rule 2).
const FOLD_INDENT: usize = 8;

/// Format a parsed program (or any expression) into canonical source
/// text. The result ends with exactly one `\n` (empty input renders
/// as an empty string).
pub fn format(expr: &Expr) -> String {
    // An empty source file parses to a single `Null` literal
    // (`parse_block` materializes it for zero statements); render it
    // back as an empty file instead of the text `NULL`.
    if matches!(expr, Expr::Literal(Literal::Null, _)) && is_synthetic_null_root(expr) {
        return String::new();
    }
    match expr {
        // Top-level block: statements on their own lines (rules 3, 7).
        Expr::Block { exprs, .. } => {
            let mut out = String::new();
            for (i, e) in exprs.iter().enumerate() {
                out.push_str(&render(e, 0));
                if i + 1 < exprs.len() {
                    out.push_str(";\n");
                }
            }
            out.push('\n');
            out
        }
        other => format!("{}\n", render(other, 0)),
    }
}

/// The synthesized root of an empty program is a `Null` literal whose
/// span starts at 0:0. A user-written `NULL;` also produces a bare
/// `Null`, but distinguishing them is impossible on the AST alone —
/// treat any top-level bare `NULL` as the empty program (both round-
/// trip to the same AST, so idempotency holds either way).
fn is_synthetic_null_root(expr: &Expr) -> bool {
    matches!(expr, Expr::Literal(Literal::Null, _))
}

// ── inline rendering ────────────────────────────────────────────────

/// Where a node sits, which decides how a multi-statement block is
/// written.
///
/// §16.3 rule 7 wants a multi-statement block written across lines,
/// one statement per line. That is possible only where the
/// **enclosing syntax supplies the parentheses**: an `IF` / `WHILE` /
/// `FOR` branch, a function body, a `MATCH` clause body. Everywhere
/// else the block must carry its own parentheses — `(a; b)` — because
/// a block *statement* and a statement *sequence* are different
/// programs: `((a; b); c)` is one statement, `(a; b; c)` is three.
///
/// Dropping those parentheses is not a cosmetic issue: the result
/// does not parse back (`F(a;\nb)` is `E0011`), so the program would
/// have **no** canonical form at all (appendix A.3).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// An expression (or statement) position: a multi-statement
    /// block keeps its own parentheses and is written on one line,
    /// `(a; b)`.
    Bracketed,
    /// A branch-body position: the enclosing syntax supplies the
    /// parentheses, so the block is written across lines, one
    /// statement per line. A block in this position has **no**
    /// single-line form.
    Implicit,
    /// A subtree that must stay on one line — the expression inside
    /// `${…}` (a string literal may not contain a raw LF, §1.8:
    /// `E0002`). Every block in such a subtree keeps its parentheses.
    OneLine,
}

impl Slot {
    /// The slot of a child in an expression position (a call
    /// argument, a `LET` value, an array item, a condition …).
    fn expr(self) -> Slot {
        match self {
            Slot::OneLine => Slot::OneLine,
            _ => Slot::Bracketed,
        }
    }

    /// The slot of a child in a branch-body position (an `IF`
    /// branch, a function body, a `MATCH` clause body).
    fn branch(self) -> Slot {
        match self {
            Slot::OneLine => Slot::OneLine,
            _ => Slot::Implicit,
        }
    }
}

/// Render `e` on a single line, keeping **every** multi-statement
/// block in its parenthesized form `(a; b)`.
///
/// This is the form used inside a string literal: §1.8 forbids a raw
/// LF there, so the canonical multi-line block form cannot be used.
/// The parenthesized form parses back to the same block (appendix A.2
/// `Primary = … | "(" Block ")"`), so the interpolation keeps its
/// meaning — and, unlike the empty `${}` the old code produced, it
/// keeps its side effects.
///
/// Total: with `Slot::OneLine` no subtree can fail to render, so
/// there is no "no form" case to fall back from. A silent fallback
/// (an empty string) would drop the expression — and break
/// idempotency, since `"${}"` formats to `""` (SR-004).
fn render_inline_one_line(e: &Expr) -> String {
    render_inline_impl(e, Slot::OneLine).expect("one-line rendering is total")
}

fn render_inline_impl(e: &Expr, slot: Slot) -> Option<String> {
    Some(match e {
        Expr::Literal(lit, _) => render_literal(lit),
        Expr::Var(name, _) => name.clone(),
        Expr::Call { name, args, .. } => {
            let parts = render_args_inline(args, slot.expr())?;
            format!("{}({})", name, parts.join(", "))
        }
        Expr::Block { exprs, .. } => {
            // Mirrors `parse_block`: a single-statement block parses
            // back to the bare expression, so inline it.
            if exprs.len() == 1 {
                return render_inline_impl(&exprs[0], slot);
            }
            match slot {
                // A branch body: the enclosing syntax supplies the
                // parentheses and §16.3 rule 7 wants the statements
                // one per line ⇒ no single-line form.
                Slot::Implicit => return None,
                // Everywhere else the block must keep its own
                // parentheses, or the output would not parse back.
                _ => {
                    let parts: Vec<String> = exprs
                        .iter()
                        .map(|s| render_inline_impl(s, slot.expr()))
                        .collect::<Option<Vec<_>>>()?;
                    return Some(format!("({})", parts.join("; ")));
                }
            }
        }
        Expr::Array { items, .. } => {
            if items.is_empty() {
                // Rule 10: empty collections never render `[]`.
                "ARRAY()".to_string()
            } else {
                let parts = render_args_inline(items, slot.expr())?;
                format!("[{}]", parts.join(", "))
            }
        }
        Expr::Dict { entries, .. } => {
            if entries.is_empty() {
                // Rule 10.
                "DICT()".to_string()
            } else {
                let mut parts = Vec::new();
                for (k, v) in entries {
                    parts.push(format!(
                        "{}: {}",
                        render_inline_impl(k, slot.expr())?,
                        render_inline_impl(v, slot.expr())?
                    ));
                }
                format!("[{}]", parts.join(", "))
            }
        }
        Expr::Let {
            name,
            mut_,
            type_annotation,
            value,
            ..
        } => {
            let ann = type_annotation.as_ref().map(type_ann_text);
            let v = render_inline_impl(value, slot.expr())?;
            let kw = if *mut_ { "LET MUT" } else { "LET" };
            match ann {
                Some(a) => format!("{}({}: {}, {})", kw, name, a, v),
                None => format!("{}({}, {})", kw, name, v),
            }
        }
        Expr::LetPattern {
            pattern,
            type_annotation,
            value,
            ..
        } => {
            let ann = type_annotation.as_ref().map(type_ann_text);
            let p = render_pattern_inline(pattern);
            let v = render_inline_impl(value, slot.expr())?;
            match ann {
                Some(a) => format!("LET({}: {}, {})", p, a, v),
                None => format!("LET({}, {})", p, v),
            }
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let c = render_inline_impl(cond, slot.expr())?;
            let t = render_inline_impl(then_branch, slot.branch())?;
            match else_branch {
                Some(e) => format!(
                    "IF({}, {}, {})",
                    c,
                    t,
                    render_inline_impl(e, slot.branch())?
                ),
                None => format!("IF({}, {})", c, t),
            }
        }
        Expr::While { cond, body, .. } => {
            format!(
                "WHILE({}, {})",
                render_inline_impl(cond, slot.expr())?,
                render_inline_impl(body, slot.branch())?
            )
        }
        Expr::For {
            var, iter, body, ..
        } => {
            format!(
                "FOR({}, {}, {})",
                var,
                render_inline_impl(iter, slot.expr())?,
                render_inline_impl(body, slot.branch())?
            )
        }
        Expr::Return { value, .. } => match value {
            Some(v) => format!("RETURN({})", render_inline_impl(v, slot.expr())?),
            None => "RETURN()".to_string(),
        },
        Expr::Break { .. } => "BREAK()".to_string(),
        Expr::Continue { .. } => "CONTINUE()".to_string(),
        Expr::Fun {
            name,
            params,
            return_type,
            body,
            ..
        } => {
            let ps = render_params_inline(params);
            let head = match name {
                Some(n) => format!("FUN({}({})", n, ps),
                None => format!("FUN(({})", ps),
            };
            let head = match return_type {
                Some(rt) => format!("{}: {}", head, type_ann_text(rt)),
                None => head,
            };
            format!("{}, {})", head, render_inline_impl(body, slot.branch())?)
        }
        Expr::Ok { value, .. } => format!("OK({})", render_inline_impl(value, slot.expr())?),
        Expr::Err { value, .. } => format!("ERR({})", render_inline_impl(value, slot.expr())?),
        Expr::Panic { value, .. } => {
            format!("PANIC({})", render_inline_impl(value, slot.expr())?)
        }
        Expr::Try { value, .. } => format!("TRY({})", render_inline_impl(value, slot.expr())?),
        Expr::IsOk { value, .. } => {
            format!("IS_OK({})", render_inline_impl(value, slot.expr())?)
        }
        Expr::IsErr { value, .. } => {
            format!("IS_ERR({})", render_inline_impl(value, slot.expr())?)
        }
        Expr::OrDie { value, default, .. } => {
            format!(
                "OR_DIE({}, {})",
                render_inline_impl(value, slot.expr())?,
                render_inline_impl(default, slot.expr())?
            )
        }
        Expr::Match {
            value,
            clauses,
            default,
            // v0.10 Step 8:省略的 default 臂**不要**补写成 `, NULL`。
            // 语义一样(spec §7.6),但补出来会让「作者兜了底」和「作者漏了
            // 分支」在源码里长得一模一样 —— 正是 Step 8 要报的那个区别。
            default_synthetic,
            ..
        } => {
            let cs = render_clauses_inline(clauses, slot.expr())?;
            let head = format!(
                "MATCH({}, [{}]",
                render_inline_impl(value, slot.expr())?,
                cs
            );
            if *default_synthetic {
                format!("{head})")
            } else {
                format!("{head}, {})", render_inline_impl(default, slot.expr())?)
            }
        }
        Expr::Import { path, names, .. } => {
            format!("IMPORT({}, [{}])", quote(path), render_names_inline(names))
        }
        Expr::Export { names, .. } => format!("EXPORT([{}])", render_names_inline(names)),
        // v0.10 Step 6: SEALED renders in the same prefix-call form the
        // parser accepts, so `wlwl fmt` output round-trips.
        Expr::Sealed { names, .. } => format!("SEALED([{}])", render_names_inline(names)),
    })
}

fn render_args_inline(args: &[Expr], slot: Slot) -> Option<Vec<String>> {
    args.iter().map(|a| render_inline_impl(a, slot)).collect()
}

/// The parameter list of a `FUN`, rendered on one line.
///
/// The default value of a parameter lives in an expression position,
/// so it uses the one-line form: a default value is part of the
/// parameter *head*, which is a single line by construction.
fn render_params_inline(params: &[FunParam]) -> String {
    let mut parts = Vec::new();
    for p in params {
        let mut s = String::new();
        if p.is_rest {
            s.push('*');
        }
        s.push_str(&p.name);
        if let Some(ann) = &p.type_annotation {
            s.push_str(": ");
            s.push_str(&type_ann_text(ann));
        }
        if let Some(d) = &p.default_expr {
            s.push_str(" = ");
            s.push_str(&render_inline_one_line(d));
        }
        parts.push(s);
    }
    parts.join(", ")
}

fn render_clauses_inline(clauses: &[wlwl_ast::MatchClause], slot: Slot) -> Option<String> {
    let mut parts = Vec::new();
    for c in clauses {
        parts.push(format!(
            "[{}, {}]",
            render_pattern_inline(&c.pattern),
            render_inline_impl(&c.body, slot)?
        ));
    }
    Some(parts.join(", "))
}

fn render_names_inline(names: &[wlwl_ast::ImportName]) -> String {
    let mut parts = Vec::new();
    for n in names {
        match &n.alias {
            Some(a) => parts.push(format!("{}: {}", quote(&n.name), quote(a))),
            None => parts.push(quote(&n.name)),
        }
    }
    parts.join(", ")
}

/// Render a pattern. Total: a pattern's dict key is always a literal
/// (the parser turns a literal-like pattern into the key expression),
/// so no pattern contains a multi-statement block.
fn render_pattern_inline(p: &Pattern) -> String {
    match p {
        Pattern::Ident(name, _) => name.clone(),
        Pattern::Wildcard(_) => "_".to_string(),
        Pattern::Literal(lit, _) => render_literal(lit),
        Pattern::Array(items, rest, _) => {
            let mut parts: Vec<String> = Vec::new();
            for i in items {
                parts.push(render_pattern_inline(i));
            }
            if let Some(r) = rest {
                parts.push(format!("*{}", render_pattern_inline(r)));
            }
            format!("[{}]", parts.join(", "))
        }
        Pattern::Dict(entries, _) => {
            let mut parts = Vec::new();
            for (k, v) in entries {
                parts.push(format!(
                    "{}: {}",
                    render_inline_one_line(k),
                    render_pattern_inline(v)
                ));
            }
            format!("[{}]", parts.join(", "))
        }
        Pattern::Constructor { name, inner, .. } => {
            format!("{}({})", name, render_pattern_inline(inner))
        }
    }
}

// ── literal / type rendering ────────────────────────────────────────

fn render_literal(lit: &Literal) -> String {
    match lit {
        Literal::Integer(n) => n.to_string(),
        Literal::Float(f) => render_float(*f),
        Literal::String(s) => quote(s),
        Literal::Boolean(true) => "TRUE".to_string(),
        Literal::Boolean(false) => "FALSE".to_string(),
        Literal::Null => "NULL".to_string(),
        // v0.6 §1.8: interpolated string. Text segments are emitted
        // verbatim (the outer quotes wrap the whole string); only
        // `escape` semantics are needed (handled by `escape_str_text`
        // which writes the right backslash sequences).
        Literal::Interpolated(parts) => {
            let mut out = String::with_capacity(parts.len() * 8);
            out.push('"');
            for p in parts {
                match p {
                    StrPart::Text(s) => out.push_str(&escape_str_text(s)),
                    StrPart::Expr(e) => {
                        out.push_str("${");
                        // [SR-004] The expression must never be dropped.
                        // A multi-statement block has no canonical
                        // single-line form, but a string literal may
                        // not contain a raw LF (§1.8: `E0002`), so the
                        // slot uses the parenthesized one-line form
                        // `(a; b)` — which parses back to the same
                        // block and keeps the side effects. The old
                        // `unwrap_or_default()` wrote an **empty**
                        // `${}`: the expression was silently lost and
                        // `"${}"` formatted to `""`, so the formatter
                        // was not idempotent and the program had no
                        // canonical form.
                        out.push_str(&render_inline_one_line(e));
                        out.push('}');
                    }
                }
            }
            out.push('"');
            out
        }
    }
}

/// Escape a string-segment body for embedding inside an interpolated
/// string literal (v0.6 §1.8). The outer `"..."` is added by the
/// caller; this only handles the in-string escapes (`\n`, `\t`, `\\`,
/// `\"`, `\$`, etc.).
fn escape_str_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            other => out.push(other),
        }
    }
    out
}

/// Floats must re-parse as floats: `1.0` must never render as `1`
/// (the lexer would read it back as an INTEGER). Rust's `{}` already
/// round-trips the significand; we only need to guarantee a `.` or
/// exponent is present.
fn render_float(f: f64) -> String {
    let s = format!("{}", f);
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{}.0", s)
    }
}

/// Escape a string for a `"`-bounded literal (§16.3 rule 5). The
/// escape set matches the lexer exactly (`\n \t \r \\ \" \0`,
/// see `wlwl-lexer::read_string`), so quoting is an exact inverse
/// of lexing and non-ASCII passes through unescaped.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            // §1.8 lists `\$` in the escape set: it is how a **literal**
            // `$` is written. Without this escape the formatter would
            // turn the value `a${b}` into the source `"a${b}"` — which
            // re-parses as an *interpolation* of `b` ⇒ the program's
            // meaning changes (and `\$` even turns into a runtime
            // `E0020` for an undefined name).
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Canonical type-annotation text. The AST's `text` field preserves
/// the raw source spelling (whitespace as typed), so we rebuild from
/// the structured `TypeExpr` instead. `[]` is the canonical bracket
/// form (spec §2.4 examples, strict_types tests).
fn type_ann_text(ann: &TypeAnnotation) -> String {
    type_expr_text(&ann.expr)
}

fn type_expr_text(t: &TypeExpr) -> String {
    match t {
        TypeExpr::Ident { name, .. } => name.clone(),
        TypeExpr::Array { element, .. } => {
            format!("ARRAY[{}]", type_expr_text(element))
        }
        TypeExpr::Generic { name, args, .. } => {
            // [v0.10.1 / R10-020] 空 `args` 必须按 `Named` 的形态渲染。
            //
            // 解析器会把「解析完还有剩余 token」的标注收成
            // `Generic { name: "<剩余 token>", args: [] }` —— 兜底吸收路径。
            // 旧渲染无条件输出 `name[...]`,于是 `DICT<STRING>`(解析成
            // `Generic { name: "< STRING >", args: [] }`)被写成
            // `< STRING >[]`,再解析就是 `E0010: expected type expression,
            // got '<'`。这是**输出非法输入的唯一路径**:能被 parse 出来的
            // `TypeExpr` 一定能被 fmt 写回去。
            if args.is_empty() {
                return name.clone();
            }
            let parts: Vec<String> = args.iter().map(type_expr_text).collect();
            format!("{}[{}]", name, parts.join(", "))
        }
        // [v0.10 Step 9] 带约束的变量:`T: Comparable`。这渲染成**源码能
        // 解析回去**的形状(约束的 `:` 在方括号内,`parse_braced` 认识它),
        // 所以 `wlwl fmt` 对泛型标注是幂等的。
        TypeExpr::Bounded { name, bound, .. } => {
            format!("{}: {}", name, type_expr_text(bound))
        }
    }
}

// ── full rendering (with folding) ───────────────────────────────────

/// Render `e` starting at column `indent` (in spaces). May span
/// multiple lines; never ends with a newline.
///
/// The node sits in an expression position, so a multi-statement
/// block keeps its own parentheses (`(a; b)`).
pub fn render(e: &Expr, indent: usize) -> String {
    render_in(e, indent, Slot::Bracketed)
}

/// Render `e` in the given slot (see [`Slot`]).
fn render_in(e: &Expr, indent: usize, slot: Slot) -> String {
    // Rule 9 routes around the inline attempt: CLASS members always
    // fold one per line, however short the class.
    if let Expr::Call { name, args, .. } = e {
        if name == "CLASS" {
            if let Some(out) = render_class(name, args, indent) {
                return out;
            }
        }
    }
    // Try the inline form first; fold when it does not exist (a multi-
    // statement block in a branch position) or would overflow the line
    // budget.
    if let Some(inline) = render_inline_impl(e, slot) {
        if indent + inline.len() <= MAX_LINE {
            return inline;
        }
    }
    match e {
        Expr::Block { exprs, .. } => match slot {
            // A branch body: the enclosing syntax supplies the
            // parentheses, so the statements go one per line.
            Slot::Implicit => render_block_body(exprs, indent),
            // Everywhere else the block must keep its own parentheses.
            // The one-line form is the only one that parses back, so
            // it is emitted even if it overflows the line budget
            // (rule 2's folding contract does not cover block nodes).
            _ => render_inline_one_line(e),
        },
        Expr::Call { name, args, .. } => {
            let slots: Vec<(&Expr, Slot)> = args.iter().map(|a| (a, Slot::Bracketed)).collect();
            render_folded_slots(name, &slots, indent)
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let mut slots: Vec<(&Expr, Slot)> = vec![
                (cond.as_ref(), Slot::Bracketed),
                (then_branch.as_ref(), Slot::Implicit),
            ];
            if let Some(e) = else_branch {
                slots.push((e.as_ref(), Slot::Implicit));
            }
            render_folded_slots("IF", &slots, indent)
        }
        Expr::While { cond, body, .. } => render_folded_slots(
            "WHILE",
            &[
                (cond.as_ref(), Slot::Bracketed),
                (body.as_ref(), Slot::Implicit),
            ],
            indent,
        ),
        Expr::For {
            var, iter, body, ..
        } => {
            let head = Expr::Var(var.clone(), wlwl_ast::Span::dummy());
            render_folded_slots(
                "FOR",
                &[
                    (&head, Slot::Bracketed),
                    (iter.as_ref(), Slot::Bracketed),
                    (body.as_ref(), Slot::Implicit),
                ],
                indent,
            )
        }
        Expr::Fun {
            name,
            params,
            return_type,
            body,
            ..
        } => render_fun(name.as_deref(), params, return_type.as_ref(), body, indent),
        Expr::Match {
            value,
            clauses,
            default,
            default_synthetic,
            ..
        } => render_match(value, clauses, default, default_synthetic, indent),
        Expr::Let {
            name,
            mut_,
            type_annotation,
            value,
            ..
        } => {
            let kw = if *mut_ { "LET MUT" } else { "LET" };
            let head = match type_annotation {
                Some(a) => format!("{}({}: {}", kw, name, type_ann_text(a)),
                None => format!("{}({}", kw, name),
            };
            render_folded_head(&head, &[(value.as_ref(), Slot::Bracketed)], indent)
        }
        Expr::LetPattern {
            pattern,
            type_annotation,
            value,
            ..
        } => {
            let head = match type_annotation {
                Some(a) => format!(
                    "LET({}: {}",
                    render_pattern_inline(pattern),
                    type_ann_text(a)
                ),
                None => format!("LET({}", render_pattern_inline(pattern)),
            };
            render_folded_head(&head, &[(value.as_ref(), Slot::Bracketed)], indent)
        }
        Expr::Return { value, .. } => match value {
            Some(v) => render_folded_slots("RETURN", &[(v.as_ref(), Slot::Bracketed)], indent),
            None => "RETURN()".to_string(),
        },
        Expr::OrDie { value, default, .. } => render_folded_slots(
            "OR_DIE",
            &[
                (value.as_ref(), Slot::Bracketed),
                (default.as_ref(), Slot::Bracketed),
            ],
            indent,
        ),
        Expr::Ok { value, .. } => {
            render_folded_slots("OK", &[(value.as_ref(), Slot::Bracketed)], indent)
        }
        Expr::Err { value, .. } => {
            render_folded_slots("ERR", &[(value.as_ref(), Slot::Bracketed)], indent)
        }
        Expr::Panic { value, .. } => {
            render_folded_slots("PANIC", &[(value.as_ref(), Slot::Bracketed)], indent)
        }
        Expr::Try { value, .. } => {
            render_folded_slots("TRY", &[(value.as_ref(), Slot::Bracketed)], indent)
        }
        Expr::IsOk { value, .. } => {
            render_folded_slots("IS_OK", &[(value.as_ref(), Slot::Bracketed)], indent)
        }
        Expr::IsErr { value, .. } => {
            render_folded_slots("IS_ERR", &[(value.as_ref(), Slot::Bracketed)], indent)
        }
        _ => {
            // No multiline form for this node (e.g. a very long literal
            // or an array holding a multi-statement block). Emit the
            // one-line text even if it overflows — rule 2's folding
            // contract only covers call-shaped nodes, and splitting
            // them would break re-parsing.
            render_inline_one_line(e)
        }
    }
}

/// Multi-statement block body: one statement per line, `;` after
/// every statement except the last (rules 3, 7). Contract (shared by
/// all `render` entry points): the returned text's FIRST line is not
/// indented (the caller places it), every continuation line is fully
/// indented to its own column.
fn render_block_body(exprs: &[Expr], indent: usize) -> String {
    let pad = " ".repeat(indent);
    let mut out = String::new();
    for (i, e) in exprs.iter().enumerate() {
        // A statement is an expression position: a block statement
        // must keep its own parentheses, or `((a; b); c)` would come
        // back as three statements.
        out.push_str(&render_in(e, indent, Slot::Bracketed));
        if i + 1 < exprs.len() {
            out.push_str(";\n");
            out.push_str(&pad);
        }
    }
    out
}

/// Fold a call-shaped node: one argument per line at `indent + 8`
/// (§16.3 rule 2), no trailing comma (rule 4), 1 space after `,`
/// is provided by the newline (rule 6).
fn render_folded_slots(name: &str, args: &[(&Expr, Slot)], indent: usize) -> String {
    let inner = indent + FOLD_INDENT;
    let mut out = format!("{}(\n", name);
    for (i, (a, slot)) in args.iter().enumerate() {
        out.push_str(&" ".repeat(inner));
        out.push_str(&render_in(a, inner, *slot));
        if i + 1 < args.len() {
            out.push_str(",\n");
        }
    }
    out.push('\n');
    out.push_str(&" ".repeat(indent));
    out.push(')');
    out
}

/// Like `render_folded_slots`, but the opening line is pre-built
/// without its trailing comma (used when the head carries non-`Expr`
/// payload, e.g. `LET(x: T`); the comma is added here.
fn render_folded_head(head: &str, args: &[(&Expr, Slot)], indent: usize) -> String {
    let inner = indent + FOLD_INDENT;
    let mut out = format!("{},\n", head);
    for (i, (a, slot)) in args.iter().enumerate() {
        out.push_str(&" ".repeat(inner));
        out.push_str(&render_in(a, inner, *slot));
        if i + 1 < args.len() {
            out.push_str(",\n");
        }
    }
    out.push('\n');
    out.push_str(&" ".repeat(indent));
    out.push(')');
    out
}

/// `FUN((params): RET, body)` / `FUN(name(params): RET, body)`,
/// folding the parameter list and body as two "arguments" when the
/// inline form does not fit or the body is a multi-statement block.
fn render_fun(
    name: Option<&str>,
    params: &[FunParam],
    return_type: Option<&TypeAnnotation>,
    body: &Expr,
    indent: usize,
) -> String {
    let inner = indent + FOLD_INDENT;
    let head = match name {
        Some(n) => format!("FUN({}(", n),
        None => "FUN((".to_string(),
    };

    // Inline attempt.
    let ps = render_params_inline(params);
    let head_inline = match return_type {
        Some(rt) => format!("{}{}): {}", head, ps, type_ann_text(rt)),
        None => format!("{}{})", head, ps),
    };
    // The body is a branch body: the `FUN` syntax supplies the
    // parentheses, so a multi-statement body is written across lines
    // and has no single-line form.
    if let Some(b) = render_inline_impl(body, Slot::Implicit) {
        let inline = format!("{}, {})", head_inline, b);
        if indent + inline.len() <= MAX_LINE {
            return inline;
        }
    }

    // Folded: parameter list (with return type) on its own line,
    // body on the next.
    let mut out = format!("{},\n", head_inline);
    out.push_str(&" ".repeat(inner));
    out.push_str(&render_in(body, inner, Slot::Implicit));
    out.push('\n');
    out.push_str(&" ".repeat(indent));
    out.push(')');
    out
}

/// `MATCH(value, clauses[, default])`: fold to one clause per line.
///
/// [REVIEW P0-1] `default_synthetic` 必须透传到**两条**路径。v0.10 Step 8 让
/// parser 记住「作者省略了 default 臂」,因为 §7.4 的 `E0116` 只在
/// 「缺构造子 **且** default 被省略」时才报 —— 一旦把省略的 default 臂
/// 补写成 `NULL`,重解析后 `default_synthetic` 变 `false`,`E0116` 就被
/// 静默关掉了。inline 路径原本已经尊重它,folded 路径漏了,导致同一条 AST
/// 有两种 canonical 形态:短的省略 `NULL`,长的写出 `NULL`。
fn render_match(
    value: &Expr,
    clauses: &[wlwl_ast::MatchClause],
    default: &Expr,
    default_synthetic: &bool,
    indent: usize,
) -> String {
    let inner = indent + FOLD_INDENT;
    let mut out = "MATCH(\n".to_string();
    out.push_str(&" ".repeat(inner));
    out.push_str(&render_in(value, inner, Slot::Bracketed));
    out.push_str(",\n");
    out.push_str(&" ".repeat(inner));
    out.push_str("[\n");
    let clause_indent = inner + INDENT;
    for (i, c) in clauses.iter().enumerate() {
        out.push_str(&" ".repeat(clause_indent));
        out.push('[');
        out.push_str(&render_pattern_inline(&c.pattern));
        out.push_str(",\n");
        out.push_str(&" ".repeat(clause_indent + INDENT));
        // The clause body is an expression position (the parser reads
        // it with `parse_expr`), so a multi-statement block keeps its
        // own parentheses.
        out.push_str(&render_in(&c.body, clause_indent + INDENT, Slot::Bracketed));
        out.push('\n');
        out.push_str(&" ".repeat(clause_indent));
        out.push(']');
        if i + 1 < clauses.len() {
            out.push_str(",\n");
        }
    }
    out.push('\n');
    out.push_str(&" ".repeat(inner));
    out.push(']');
    if !*default_synthetic {
        out.push_str(",\n");
        out.push_str(&" ".repeat(inner));
        out.push_str(&render_in(default, inner, Slot::Bracketed));
    }
    out.push('\n');
    out.push_str(&" ".repeat(indent));
    out.push(')');
    out
}

/// Rule 9: `CLASS(name, parent, [...])` with members one per line.
/// Returns `None` when the shape does not match (then it is treated
/// as an ordinary call).
fn render_class(name: &str, args: &[Expr], indent: usize) -> Option<String> {
    if args.len() != 3 {
        return None;
    }
    let members = match &args[2] {
        Expr::Array { items, .. } if !items.is_empty() => items,
        _ => return None,
    };
    let head = render_inline_one_line(&args[0]);
    let parent = render_inline_one_line(&args[1]);
    let member_indent = indent + INDENT;
    let mut out = format!("{}({}, {}, [\n", name, head, parent);
    for (i, m) in members.iter().enumerate() {
        out.push_str(&" ".repeat(member_indent));
        out.push_str(&render_in(m, member_indent, Slot::Bracketed));
        if i + 1 < members.len() {
            out.push_str(",\n");
        }
    }
    out.push('\n');
    out.push_str(&" ".repeat(indent));
    out.push_str("])");
    Some(out)
}
