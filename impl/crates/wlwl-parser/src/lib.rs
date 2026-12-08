//! WLWL parser (hand-written recursive descent).
//!
//! Phase 2 grammar (v0.3 §3-§13, subset):
//! ```text
//! program     := block
//! block       := (statement ';')* (statement)?
//! statement   := expression
//! expression  := let | control_expr | error_expr | import_export | call_or_ident | literal | '(' block ')'
//! let         := 'LET' '(' IDENT ',' expression ')'
//! control_expr :=
//!     | 'IF'    '(' expr ',' expr (',' expr)? ')'
//!     | 'WHILE' '(' expr ',' expr ')'
//!     | 'FOR'   '(' IDENT ',' expr ',' expr ')'
//!     | 'FUN'   '(' '(' (IDENT (',' IDENT)*)? ')' ',' expr ')'
//!     | 'RETURN' '(' (expr)? ')'
//!     | 'BREAK'   '(' ')'
//!     | 'CONTINUE' '(' ')'
//! error_expr  :=
//!     | 'OK'     '(' expr ')'
//!     | 'ERR'    '(' expr ')'
//!     | 'PANIC'  '(' expr ')'
//!     | 'TRY'    '(' expr ')'
//!     | 'IS_OK'  '(' expr ')'
//!     | 'IS_ERR' '(' expr ')'
//!     | 'OR_DIE' '(' expr ',' expr ')'
//! import_export :=
//!     | 'IMPORT' '(' STRING ',' '[' (import_item (',' import_item)*)? ']' ')'
//!     | 'EXPORT' '(' '[' (import_item (',' import_item)*)? ']' ')'
//! import_item := IDENT (':' IDENT)?
//! call_or_ident := IDENT_OR_OP ( '(' (expression (',' expression)*)? ')' )?
//! literal     := INTEGER | FLOAT | STRING | TRUE | FALSE | NULL | array | dict
//! array       := '[' (expression (',' expression)*)? ']'
//! dict        := '[' (expression ':' expression (',' expression ':' expression)*)? ']'
//! ```
//!
//! Error codes (v0.3 §14.4):
//! - E0010 expected expression
//! - E0011 expected ')'
//! - E0012 expected ','
//! - E0013 expected ';'
//! - E0014 RETURN/BREAK/CONTINUE in illegal position
//! - E0020 undefined name (emitted at eval time, not parse)
//! - E0043 namespace path syntax error

// P4-G1-007: `WlwlError` is large by design (carries spec §14.2
// diagnostic schema with trace + cause + location + suggestion);
// restructuring it is out of scope for Phase G1. Allowed at the
// crate level rather than per-function because almost every public
// API in this parser returns `WlwlResult<_>`.
#![allow(clippy::result_large_err)]

use wlwl_ast::{
    Expr, FunParam, ImportName, Literal, MatchClause, Pattern, Span, StrPart, TypeAnnotation,
    TypeExpr,
};
use wlwl_error::{extract_line, Location, Suggestion, WlwlDiagnostic, WlwlError, WlwlResult};
use wlwl_lexer::{lex, Token, TokenKind};

// Re-export `ErrorCode` so external test code (and downstream tools)
// can match on it without taking a direct dependency on
// `wlwl-error`. The internal `use` below aliases the same type to
// the bare name `ErrorCode` so production code can keep writing
// `EC::E0010` etc. unchanged.
pub use wlwl_error::ErrorCode;
use wlwl_error::ErrorCode as EC;

pub mod work;
pub use work::{parser_work_counters, reset_parser_work_counters, ParserWorkCounters};

/// Non-fatal diagnostic emitted by the parser (v0.3 §14.5 warning
/// codes). Returned alongside the `Expr` from `parse_with_warnings`
/// so the caller can choose whether to surface them, batch them
/// into a strict-mode lint, or apply `suggestion_code` patches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub code: ErrorCode,
    pub message: String,
    /// Source span the warning applies to.
    pub span: (u32, u32, u32, u32),
}

impl Warning {
    pub fn new(code: ErrorCode, message: impl Into<String>, span: (u32, u32, u32, u32)) -> Self {
        Self {
            code,
            message: message.into(),
            span,
        }
    }
}

/// Parse source code into a single block expression (the whole program).
pub fn parse(input: &str, file: &str) -> WlwlResult<Expr> {
    parse_with_warnings(input, file).map(|(e, _)| e)
}

/// Parse source code and also collect any non-fatal warnings.
///
/// The current parser emits at most W0020 (mixed array/dict literal,
/// v0.3 §4.5). Static semantic warnings (unused bindings, duplicate
/// LET, ...) live in [`lint`], a post-parse walk; the two channels
/// merge in `wlwl check`.
pub fn parse_with_warnings(input: &str, file: &str) -> WlwlResult<(Expr, Vec<Warning>)> {
    let toks = lex(input, file)?;
    let mut p = Parser {
        toks,
        pos: 0,
        file: file.to_string(),
        source: input.to_string(),
        warnings: Vec::new(),
        // [v0.10.1 / R10-021] 入口块由 `parse_block(false)` 置真。
        module_top: false,
    };
    let block = p.parse_block(false)?;
    p.expect(TokenKind::Eof)?;
    let warnings = std::mem::take(&mut p.warnings);
    Ok((block, warnings))
}

// ── Phase E4: post-parse linter walk ────────────────────────────────

/// Static semantic warnings collected by a post-parse walk over the
/// AST (Phase E4, plan §5.13). The parser's own warnings (W0020)
/// come from `parse_with_warnings`; this walk adds the name-level
/// checks that need scope knowledge:
///
/// - `W0010` unused LET binding (`_`-prefixed names are silenced)
/// - `W0011` unused function parameter (`_`-prefixed names silenced,
///   per the v0.3 §14.5 note)
/// - `W0012` duplicate LET of the same name in one scope
///
/// All are non-blocking; the caller decides whether to surface them
/// (`wlwl check` prints them) or promote them in a strict mode.
pub fn lint(expr: &Expr) -> Vec<Warning> {
    let mut l = Linter {
        warnings: Vec::new(),
        scopes: Vec::new(),
    };
    // Root scope: the program body (needed because a single-statement
    // program parses to the bare statement, not a Block).
    l.scopes.push(Vec::new());
    l.walk(expr);
    l.leave_scope();
    l.warnings
}

/// [v0.10.2 / §11.3] `W0013` 用的字面量形态标签。
///
/// 返回 `None` 表示「判不了」——非字面量表达式一律返回 `None`,于是
/// `W0013` 永远不会因为需要类型推断而误报。
///
/// 两处刻意的合并:
/// - `Integer` 与 `Float` 同归 `number`:规范 §2.2 / 附录 B 第 9 条规定
///   `=(1, 1.0)` 为真、数值跨类型相等,`IF(c, 1, 2.5)` 推断为 `FLOAT`
///   而非「不一致」,所以不报。
/// - `Ok` 与 `Err` 同归 `result`:`TYPE()` 对两者都返回 `"RESULT"`(§2.1)。
fn literal_shape(e: &Expr) -> Option<&'static str> {
    match e {
        Expr::Literal(lit, _) => Some(match lit {
            Literal::Integer(_) | Literal::Float(_) => "number",
            Literal::String(_) | Literal::Interpolated(_) => "string",
            Literal::Boolean(_) => "boolean",
            Literal::Null => "null",
        }),
        Expr::Array { .. } => Some("array"),
        Expr::Dict { .. } => Some("dict"),
        Expr::Ok { .. } | Expr::Err { .. } => Some("result"),
        _ => None,
    }
}

/// One lexical scope: bindings created here, in source order, with
/// the span each would be reported at.
struct Binding {
    name: String,
    used: bool,
    span: (u32, u32, u32, u32),
    kind: BindingKind,
}

enum BindingKind {
    Let,
    Param,
}

struct Linter {
    warnings: Vec<Warning>,
    scopes: Vec<Vec<Binding>>,
}

impl Linter {
    fn walk(&mut self, e: &Expr) {
        match e {
            Expr::Var(name, span) => {
                // A read marks the binding in the nearest scope that
                // declares it (shadowing-aware).
                self.mark_used(name, span);
            }
            Expr::Call { name, args, span } => {
                // A call-by-name is a reference to the callee.
                self.mark_used_no_span(name);
                for a in args {
                    self.walk(a);
                }
                let _ = span;
            }
            Expr::Block { exprs, .. } => self.walk_block_scope(exprs),
            Expr::Let {
                name, value, span, ..
            } => {
                self.walk(value);
                self.declare(name.clone(), span, BindingKind::Let);
            }
            Expr::LetPattern { pattern, value, .. } => {
                self.walk(value);
                self.declare_pattern(pattern);
            }
            Expr::Fun {
                name, params, body, ..
            } => {
                if let Some(n) = name {
                    // Named FUN binding: `FUN(f(x), ...)` binds f in
                    // the enclosing scope.
                    self.declare(n.clone(), e.span(), BindingKind::Let);
                }
                // Function body = fresh scope; params bind there.
                self.scopes.push(Vec::new());
                {
                    let scope = self.scopes.last_mut().unwrap();
                    for p in params {
                        scope.push(Binding {
                            name: p.name.clone(),
                            used: false,
                            span: (
                                p.span.line_start,
                                p.span.col_start,
                                p.span.line_end,
                                p.span.col_end,
                            ),
                            kind: BindingKind::Param,
                        });
                    }
                }
                self.walk(body);
                self.leave_scope();
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
                span,
            } => {
                self.walk(cond);
                self.walk(then_branch);
                if let Some(el) = else_branch {
                    self.walk(el);
                    // [v0.10.2 / §11.3] `W0013` = 「`IF` 两支类型不一致」,
                    // 此前**完全没有构造点**(第三方合规审查 P2-2 实测
                    // `IF(TRUE, 1, "s")` 在 `check` 下零诊断)。
                    //
                    // 判据刻意保守:只在**两支都是字面量**且字面量形态**互斥**
                    // 时才报。理由是 `IF` 惰性 —— 运行期要比较两支类型就必须
                    // 强行求值未选中的那支,那会破坏副作用语义,所以这条只能
                    // 落在静态层;而静态层要对任意表达式推断类型,误报会淹没
                    // 真信号。字面量对字面量是我们能**零误报**判定的那一类,
                    // 其余交给开启 `gradual_typing` 后的类型层。
                    if let (Some(a), Some(b)) = (literal_shape(then_branch), literal_shape(el)) {
                        if a != b {
                            self.warnings.push(Warning::new(
                                EC::W0013,
                                format!(
                                    "IF branches have inconsistent literal shapes: \
                                     then is {a}, else is {b}"
                                ),
                                (span.line_start, span.col_start, span.line_end, span.col_end),
                            ));
                        }
                    }
                }
            }
            Expr::While { cond, body, .. } => {
                self.walk(cond);
                self.walk(body);
            }
            Expr::For {
                var, iter, body, ..
            } => {
                self.walk(iter);
                self.scopes.push(Vec::new());
                let fs = e.span();
                self.scopes.last_mut().unwrap().push(Binding {
                    name: var.clone(),
                    used: false,
                    span: (fs.line_start, fs.col_start, fs.line_end, fs.col_end),
                    kind: BindingKind::Let,
                });
                self.walk(body);
                self.leave_scope();
            }
            Expr::Match {
                value,
                clauses,
                default,
                ..
            } => {
                self.walk(value);
                for c in clauses {
                    // Pattern bindings live in the clause body scope.
                    self.scopes.push(Vec::new());
                    self.declare_pattern(&c.pattern);
                    self.walk(&c.body);
                    self.leave_scope();
                }
                self.walk(default);
            }
            Expr::Array { items, .. } => {
                for i in items {
                    self.walk(i);
                }
            }
            Expr::Dict { entries, .. } => {
                for (k, v) in entries {
                    self.walk(k);
                    self.walk(v);
                }
            }
            Expr::Return { value: Some(v), .. } => {
                self.walk(v);
            }
            Expr::Return { value: None, .. } => {}
            Expr::Ok { value, .. }
            | Expr::Err { value, .. }
            | Expr::Panic { value, .. }
            | Expr::Try { value, .. }
            | Expr::IsOk { value, .. }
            | Expr::IsErr { value, .. } => self.walk(value),
            Expr::OrDie { value, default, .. } => {
                self.walk(value);
                self.walk(default);
            }
            // IMPORT binds names; EXPORT references them.
            Expr::Import { names, .. } => {
                for n in names {
                    if let Some(a) = &n.alias {
                        let s = &n.span;
                        self.declare_spanned(
                            a.clone(),
                            (s.line_start, s.col_start, s.line_end, s.col_end),
                            BindingKind::Let,
                        );
                    }
                }
            }
            Expr::Export { names, .. } => {
                for n in names {
                    self.mark_used_no_span(&n.name);
                }
            }
            // SEALED names the module's public surface — the same
            // "reference, not definition" treatment as EXPORT. Listing a
            // name in the seal does not define it, so the undefined-name
            // lint still fires when the module never binds it.
            Expr::Sealed { names, .. } => {
                for n in names {
                    self.mark_used_no_span(&n.name);
                }
            }
            _ => {}
        }
    }

    /// A block starts a fresh lexical scope; bindings created here
    /// are checked when the scope ends.
    fn walk_block_scope(&mut self, exprs: &[Expr]) {
        self.scopes.push(Vec::new());
        for e in exprs {
            self.walk(e);
        }
        self.leave_scope();
    }

    fn declare(&mut self, name: String, span: &wlwl_ast::Span, kind: BindingKind) {
        let span = (span.line_start, span.col_start, span.line_end, span.col_end);
        self.declare_spanned(name, span, kind);
    }

    fn declare_spanned(&mut self, name: String, span: (u32, u32, u32, u32), kind: BindingKind) {
        let scope = self.scopes.last_mut().expect("declare outside any scope");
        // W0012: duplicate LET in the same scope (LET + LET only;
        // params and pattern bindings do not participate).
        if matches!(kind, BindingKind::Let) {
            if let Some(prev) = scope
                .iter_mut()
                .find(|b| b.name == name && matches!(b.kind, BindingKind::Let))
            {
                // The rebind supersedes the first binding; mark it
                // used so the duplicate only reports W0012, not an
                // additional W0010.
                prev.used = true;
                let (pl, pc) = (prev.span.0, prev.span.1);
                self.warnings.push(Warning::new(
                    EC::W0012,
                    format!(
                        "LET re-binds '{}' in the same scope (first bound at {}:{})",
                        name, pl, pc
                    ),
                    span,
                ));
            }
        }
        scope.push(Binding {
            name,
            used: false,
            span,
            kind,
        });
    }

    /// Destructuring / MATCH patterns bind every `Ident` leaf
    /// (wildcards bind nothing; `*rest` binds the rest name).
    fn declare_pattern(&mut self, p: &wlwl_ast::Pattern) {
        match p {
            wlwl_ast::Pattern::Ident(name, span) => {
                let span = (span.line_start, span.col_start, span.line_end, span.col_end);
                self.declare_spanned(name.clone(), span, BindingKind::Let);
            }
            wlwl_ast::Pattern::Array(items, rest, _) => {
                for i in items {
                    self.declare_pattern(i);
                }
                if let Some(r) = rest {
                    self.declare_pattern(r);
                }
            }
            wlwl_ast::Pattern::Dict(entries, _) => {
                for (_, v) in entries {
                    self.declare_pattern(v);
                }
            }
            wlwl_ast::Pattern::Constructor { inner, .. } => self.declare_pattern(inner),
            wlwl_ast::Pattern::Wildcard(_) | wlwl_ast::Pattern::Literal(_, _) => {}
        }
    }

    fn mark_used(&mut self, name: &str, _span: &wlwl_ast::Span) {
        self.mark_used_no_span(name);
    }

    /// Mark the nearest enclosing binding of `name` as used
    /// (shadowing-aware: inner scopes shadow outer ones).
    fn mark_used_no_span(&mut self, name: &str) {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(b) = scope.iter_mut().rev().find(|b| b.name == name) {
                b.used = true;
                return;
            }
        }
        // Not bound locally (builtin / global / undefined): fine here;
        // undefined names are a runtime E0021 concern.
    }

    fn leave_scope(&mut self) {
        let scope = self.scopes.pop().expect("unbalanced scope leave");
        for b in scope {
            if b.used {
                continue;
            }
            // `_`-prefixed names are deliberately unused.
            if b.name.starts_with('_') {
                continue;
            }
            match b.kind {
                BindingKind::Let => self.warnings.push(Warning::new(
                    EC::W0010,
                    format!("LET binding '{}' is never used", b.name),
                    b.span,
                )),
                BindingKind::Param => self.warnings.push(Warning::new(
                    EC::W0011,
                    format!(
                        "function parameter '{}' is never used (prefix with '_' to silence)",
                        b.name
                    ),
                    b.span,
                )),
            }
        }
    }
}

struct Parser {
    toks: Vec<Token>,
    pos: usize,
    file: String,
    /// Original source text, used to populate `source_line` on diagnostics
    /// (v0.3 §14.2).
    source: String,
    /// Non-fatal diagnostics collected during parsing. Currently
    /// populated by the array/dict literal check (W0020, v0.3 §4.5).
    warnings: Vec<Warning>,
    /// [v0.10.1 / R10-021] 正在解析**模块顶层块**(spec §9.1:
    /// 「`ModuleDecl` 只出现在模块顶层,不作为 `Expression`」)。
    ///
    /// 程序入口的 `parse_block(false)` 置真,任何嵌套块(`IF` 分支、
    /// 函数体……全是 `parse_block(true)`)置假。
    module_top: bool,
}

impl Parser {
    fn peek(&self) -> &TokenKind {
        &self.toks[self.pos].kind
    }

    fn peek_at(&self, offset: usize) -> &TokenKind {
        // Safe: lex always emits an EOF sentinel, so any offset is in-bounds.
        &self.toks[self.pos + offset].kind
    }

    fn span_here(&self) -> (u32, u32, u32, u32) {
        self.toks[self.pos].span
    }

    fn advance(&mut self) -> Token {
        let t = self.toks[self.pos].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn at_eof(&self) -> bool {
        matches!(self.peek(), TokenKind::Eof)
    }

    /// Convert a (line, col, line_end, col_end) token span tuple into
    /// the wlwl_ast::Span struct the AST expects. Used by the pattern
    /// parser to attach spans to leaf Pattern variants.
    fn span_tuple_to_span(&self, t: (u32, u32, u32, u32)) -> Span {
        Span {
            file: self.file.clone(),
            line_start: t.0,
            col_start: t.1,
            line_end: t.2,
            col_end: t.3,
        }
    }

    fn err_at(
        &self,
        code: ErrorCode,
        message: impl Into<String>,
        span: (u32, u32, u32, u32),
    ) -> WlwlError {
        let loc = Location {
            file: self.file.clone(),
            line: span.0,
            col: span.1,
            line_end: span.2,
            col_end: span.3,
        };
        let mut d = WlwlDiagnostic::new(code, message, loc);
        if let Some(s) = extract_line(&self.source, span.0) {
            d = d.with_source_line(s);
        }
        d = match code {
            EC::E0010 => d.with_suggestion(Suggestion::Note {
                description: concat!(
                    "an expression was expected here; common forms are: ",
                    "literals (1, 3.14, \"x\", true, [1,2], [a:1]), ",
                    "names (x, foo.bar), function calls (F(...)), ",
                    "or blocks (LET(...); ...). See v0.3 \u{00a7}5."
                )
                .into(),
            }),
            EC::E0011 => d.with_suggestion(Suggestion::Note {
                description: concat!(
                    "missing closing `)`; ",
                    "find the matching `(` on this line and count parens"
                )
                .into(),
            }),
            EC::E0012 => d.with_suggestion(Suggestion::Note {
                description:
                    "missing `,` between arguments; function calls use `(a, b, c)` not `(a b c)`"
                        .into(),
            }),
            EC::E0013 => d.with_suggestion(Suggestion::Note {
                description: "add `;` to terminate the preceding statement".into(),
            }),
            EC::E0043 => d.with_suggestion(Suggestion::Note {
                description: concat!(
                    "namespace paths must be `ns:name` (e.g. `wlwl:std.io`) ",
                    "or a relative path (`./x`, `../y`); see v0.3 \u{00a7}13.3"
                )
                .into(),
            }),
            _ => d,
        };
        d.into()
    }

    /// [SR-025] 报告一个**尾逗号**(元素表以 `,` 结尾)。
    ///
    /// 依据:附录 A.2 的六个列表产生式一律把元素表写成
    /// `X { "," X }` —— 逗号是**分隔符**,它**终结不了**列表:
    ///
    /// ```text
    /// ArrayLit    = "[" [ Expression { "," Expression } ] "]" .
    /// DictLit     = "[" Key ":" Expression { "," Key ":" Expression } ]" .
    /// ClauseArray = "[" [ Clause { "," Clause } ] "]" .
    /// name_array  = "[" [ NameItem { "," NameItem } ] "]" .
    /// ArrayPattern= "[" [ Pattern { "," Pattern } [ "," "*" identifier ] ] "]" .
    /// DictPattern = "[" Expression ":" Pattern { "," Expression ":" Pattern } ]" .
    /// ```
    ///
    /// ⇒ 尾逗号**没有产生式** ⇒ 收紧接受面(这是**破坏性**变更,迁移写法见
    /// 一致性册 §3.2 申报)。
    ///
    /// **零新增诊断码**:报既有的 `E0012` —— 本 crate 里 `E0012` 是「分隔符
    /// 槽位上的 token 不对」这一族(缺 `,` / 缺 `:` 都用它)。⚠ `E0012` 的
    /// 静态提示语是「missing `,` between arguments」,对尾逗号**不适用**
    /// ⇒ 这里**不**走 `err_at` 的静态提示表,换成一条贴题的提示。
    fn err_trailing_comma(&self, what: &str, span: (u32, u32, u32, u32)) -> WlwlError {
        let loc = Location {
            file: self.file.clone(),
            line: span.0,
            col: span.1,
            line_end: span.2,
            col_end: span.3,
        };
        let mut d =
            WlwlDiagnostic::new(EC::E0012, format!("unexpected trailing ',' in {what}"), loc);
        if let Some(s) = extract_line(&self.source, span.0) {
            d = d.with_source_line(s);
        }
        d.with_suggestion(Suggestion::Note {
            description: concat!(
                "remove the trailing ',' -- the comma separates two elements, ",
                "it never terminates the list (appendix A.2)"
            )
            .into(),
        })
        .into()
    }

    fn expect(&mut self, kind: TokenKind) -> WlwlResult<Token> {
        if std::mem::discriminant(self.peek()) == std::mem::discriminant(&kind) {
            Ok(self.advance())
        } else {
            let (line, col, _, _) = self.span_here();
            let expected = match kind {
                TokenKind::RParen => "')'",
                TokenKind::Comma => "','",
                TokenKind::Semicolon => "';'",
                TokenKind::Eof => "end of file",
                _ => "<token>",
            };
            Err(self.err_at(
                EC::E0011,
                format!("expected {}, got {:?}", expected, self.peek()),
                (line, col, line, col),
            ))
        }
    }

    fn expect_specific(&mut self, code: ErrorCode, expected: &str) -> WlwlResult<Token> {
        // [SR-022] 计量点①：**调用次数** —— 它的作用是证明计数器是活的
        // （成功路径上 `debug_formats` 恒为 0，没有这一项就无法区分
        // 「一次都没格式化」与「计数器根本没接上」）。
        work::add_parser_work(|w| w.expect_calls += 1);
        if self.at_eof() {
            let (line, col, _, _) = self.span_here();
            return Err(self.err_at(
                code,
                format!("expected {}, got end of file", expected),
                (line, col, line, col),
            ));
        }
        // Peek first; only consume if it matches. This way a mismatch
        // doesn't eat the wrong token.
        //
        // [SR-022] 修复前这里**无条件** `self.peek().clone()` +
        // `format!("{:?}", peeked)` ⇒ 解析主通道每个标点都白付一次
        // Debug 格式化分配（**哪怕匹配成功**）。现在：
        // ① 判别式比较直接看 `self.peek()`（`mem::discriminant` 只看变体
        //    标签）⇒ **不再克隆**；
        // ② 「实际 token」的调试文本**只在错误分支**才物化。
        let want = match expected {
            "'('" => TokenKind::LParen,
            "')'" => TokenKind::RParen,
            "'['" => TokenKind::LBracket,
            "']'" => TokenKind::RBracket,
            "','" => TokenKind::Comma,
            "';'" => TokenKind::Semicolon,
            "':'" => TokenKind::Colon,
            "'.'" => TokenKind::Dot,
            "'LET'" => TokenKind::Let,
            "'IF'" => TokenKind::If,
            "'WHILE'" => TokenKind::While,
            "'FOR'" => TokenKind::For,
            "'FUN'" => TokenKind::Fun,
            "'RETURN'" => TokenKind::Return,
            "'BREAK'" => TokenKind::Break,
            "'CONTINUE'" => TokenKind::Continue,
            "'OK'" => TokenKind::Ok,
            "'ERR'" => TokenKind::Err,
            "'PANIC'" => TokenKind::Panic,
            "'TRY'" => TokenKind::Try,
            // [v0.12.0 / R-4] `IS_OK` / `IS_ERR` / `OR_DIE` **不是**关键字
            // ⇒ 词法层按普通标识符处理 ⇒ 这里**没有**它们的条目。
            "'IMPORT'" => TokenKind::Import,
            "'EXPORT'" => TokenKind::Export,
            "'MATCH'" => TokenKind::Match,
            other => {
                return Err(self.err_at(
                    code,
                    format!("internal: unknown expected token '{}'", other),
                    self.toks[self.pos].span,
                ));
            }
        };
        if std::mem::discriminant(self.peek()) == std::mem::discriminant(&want) {
            Ok(self.advance())
        } else {
            // ⚠ [SR-022] 计量点②：调试文本**在这里**才被物化
            // （修复前它在匹配成功时也被物化了一次）。
            work::add_parser_work(|w| w.debug_formats += 1);
            let actual = format!("{:?}", self.peek());
            let (line, col, _, _) = self.span_here();
            Err(self.err_at(
                code,
                format!("expected {}, got {}", expected, actual),
                (line, col, line, col),
            ))
        }
    }

    /// Parse a block. If `require_semi` is true, expects ';' after each statement.
    fn parse_block(&mut self, in_paren: bool) -> WlwlResult<Expr> {
        // [v0.10.1 / R10-021] `parse_block(false)` 只在程序入口被调用一次,
        // 嵌套块一律是 `true` —— 这就是「模块顶层」的天然判据。
        let saved_module_top = self.module_top;
        self.module_top = !in_paren;
        let block = self.parse_block_inner(in_paren);
        self.module_top = saved_module_top;
        block
    }

    fn parse_block_inner(&mut self, in_paren: bool) -> WlwlResult<Expr> {
        let start_span = self.span_here();
        let mut stmts = Vec::new();

        if matches!(self.peek(), TokenKind::RParen) {
            // empty
        } else {
            loop {
                if self.at_eof() || (in_paren && matches!(self.peek(), TokenKind::RParen)) {
                    break;
                }
                let e = self.parse_expr()?;
                stmts.push(e);
                if matches!(self.peek(), TokenKind::Semicolon) {
                    self.advance();
                    // After ';', continue collecting statements.
                    if matches!(self.peek(), TokenKind::RParen | TokenKind::Eof) {
                        break;
                    }
                } else {
                    if !in_paren {
                        if self.at_eof() {
                            break;
                        }
                        let (line, col, _, _) = self.span_here();
                        return Err(self.err_at(
                            EC::E0013,
                            "expected ';' after expression",
                            (line, col, line, col),
                        ));
                    }
                    // [F-08 / v0.12.0 R-5] 嵌套块里省略必需的 `;` **同样**报
                    // `E0013`(规范 §1.10:「处于『语句位置』的表达式**必须**以
                    // `;` 结束……省略必需的 `;` 产生 `E0013`」),与模块顶层
                    // 一致。修之前这里只 `break`,由调用方的
                    // `expect_specific(EC::E0011, "')'")` 报成 `E0011`
                    // (「expected ')'」)⇒ 同一个错误(漏写 `;`)在顶层与嵌套
                    // 块里给出**不同诊断码**,按码分流的工具在嵌套块里拿不到
                    // `E0013`。
                    //
                    // ⚠ **不能**靠「期待 `)` 失败」倒推:那会把**所有** `E0011`
                    // (缺 `)`、多逗号、括号不配对……)都改成 `E0013`,等于把
                    // 另一个语法错误类别搞坏。判据只认**块终结符**:嵌套块的
                    // 终结符是 `)`(`IF` 的 then 分支还可以是 `,`);下一个 token
                    // 既不是 `;` 也不是终结符 ⇒ 省略了必需的 `;`。
                    //
                    // EOF 仍然交给调用方报 `E0011`(「expected ')', got end of
                    // file」):括号序列里**最后一个**表达式的 `;` 本来就可以
                    // 省略(§1.10),那时缺的是 `)` 而不是 `;`。
                    if self.at_eof() || matches!(self.peek(), TokenKind::RParen | TokenKind::Comma)
                    {
                        break;
                    }
                    let (line, col, _, _) = self.span_here();
                    return Err(self.err_at(
                        EC::E0013,
                        "expected ';' after expression",
                        (line, col, line, col),
                    ));
                }
            }
        }

        let end_span = self.span_here();
        let span = Span {
            file: self.file.clone(),
            line_start: start_span.0,
            col_start: start_span.1,
            line_end: end_span.2,
            col_end: end_span.3,
        };

        if stmts.is_empty() {
            return Ok(Expr::Literal(Literal::Null, span));
        }
        if stmts.len() == 1 {
            return Ok(stmts.into_iter().next().unwrap());
        }
        Ok(Expr::Block { exprs: stmts, span })
    }

    fn parse_expr(&mut self) -> WlwlResult<Expr> {
        // This entry-point span can be used by callers below; only
        // the unary branches need their own fresh span (`l2, c2`)
        // because they re-read after `advance`.
        let (_line, _col, _, _) = self.span_here();
        let kind = self.peek().clone();
        // Unary-minus sugar: `-x` desugars to `-(0, x)`. Only triggered
        // when `-` is NOT followed by `(`, so binary minus like
        // `-(a, b)` continues to work.
        //
        // v0.8 spec §1.6 / §4.3: the lexer does NOT consume a leading
        // sign (see `wlwl-lexer::read_number`, which reads bare digits
        // only). This parser branch rewrites `-x` to `-(0, x)`, the
        // binary minus applied to `0`. Observable behavior matches a
        // leading-sign literal: same `INTEGER_MIN` overflow semantics
        // per §2.2 (E0034 at the negation step), same float promotion
        // for `-<float>`.
        //
        // `NEG(x)` is registered as a 1-arg builtin
        // (`wlwl_eval::registry` §4.3, `lib.rs::builtin_neg`) but is
        // reachable only by name — this parser does NOT synthesize
        // calls to it. Use `-(0, x)` or `-x` for sugar; `NEG(x)` only
        // when the user wrote the name explicitly.
        if matches!(kind, TokenKind::Minus) && !matches!(self.peek_at(1), TokenKind::LParen) {
            let (l2, c2, _, _) = self.span_here();
            self.advance(); // '-'
            let inner = self.parse_expr()?;
            let (_, _, le, ce) = self.span_here();
            return Ok(Expr::Call {
                name: "-".to_string(),
                args: vec![
                    Expr::Literal(
                        Literal::Integer(0),
                        Span {
                            file: self.file.clone(),
                            line_start: l2,
                            col_start: c2,
                            line_end: l2,
                            col_end: c2,
                        },
                    ),
                    inner,
                ],
                span: Span {
                    file: self.file.clone(),
                    line_start: l2,
                    col_start: c2,
                    line_end: le,
                    col_end: ce,
                },
            });
        }
        // Unary-plus sugar: `+x` desugars to `+(0, x)`.
        //
        // ⚠ 规范 §1.6 的 EBNF 是**规范性**的:`int_literal = [ "+" | "-" ] int_lit .`
        // —— 前导 `+` 与前导 `-` **同形**。§1.6 的实现注也逐字写明
        // 「前导符号字面量 `+x` / `-x` 在语法分析阶段被改写为 `+(0, x)` / `-(0, x)`」。
        // 修之前只有 `-` 有这条分支,`+x` 落进 `parse_call_or_ident` 的变量分支,
        // 产出 `Var("+")` 并把操作数留给下一条语句 ⇒ 实测 `PRINT(+5);` 报
        // `E0011: expected ')', got Integer(5)`。同一形态的两种符号行为不一致,
        // 而规范把 `+` 与 `-` 并列写进了文法。
        //
        // 判据与 `Minus` 分支完全一致:只有 `+` **不接** `(` 时才是 sugar ——
        // `+(a, b)` 继续走「调用 `+`」那条路(它本来就是二元加法的调用形态)。
        if matches!(kind, TokenKind::Plus) && !matches!(self.peek_at(1), TokenKind::LParen) {
            let (l2, c2, _, _) = self.span_here();
            self.advance(); // '+'
            let inner = self.parse_expr()?;
            let (_, _, le, ce) = self.span_here();
            return Ok(Expr::Call {
                name: "+".to_string(),
                args: vec![
                    Expr::Literal(
                        Literal::Integer(0),
                        Span {
                            file: self.file.clone(),
                            line_start: l2,
                            col_start: c2,
                            line_end: l2,
                            col_end: c2,
                        },
                    ),
                    inner,
                ],
                span: Span {
                    file: self.file.clone(),
                    line_start: l2,
                    col_start: c2,
                    line_end: le,
                    col_end: ce,
                },
            });
        }
        // Phase B9 (spec §3.4): `!x` (the v0.3-compat unary form)
        // desugars to `!(x)`. Without this branch the `!` token
        // falls into `parse_call_or_ident`'s var branch (peek is
        // the operand, not LParen), which produces `Var("!")` and
        // then leaves the operand for the *next* statement to
        // consume — exactly the E0013 "expected `;` after expression"
        // parser error a bare `!TRUE;` triggers. The branch is
        // triggered only when `!` is **not** followed by `(` —
        // `!(x)` keeps the existing call path (which adds the
        // W0054 emit at the eval boundary, dispatched by
        // `builtin_not_bang_compat`).
        if matches!(kind, TokenKind::Bang) && !matches!(self.peek_at(1), TokenKind::LParen) {
            let (l2, c2, _, _) = self.span_here();
            self.advance(); // '!'
            let inner = self.parse_expr()?;
            let (_, _, le, ce) = self.span_here();
            return Ok(Expr::Call {
                name: "!".to_string(),
                args: vec![inner],
                span: Span {
                    file: self.file.clone(),
                    line_start: l2,
                    col_start: c2,
                    line_end: le,
                    col_end: ce,
                },
            });
        }
        match kind {
            TokenKind::Let => self.parse_let(),
            // §7 control flow
            TokenKind::If => self.parse_if(),
            TokenKind::While => self.parse_while(),
            TokenKind::For => self.parse_for(),
            TokenKind::Fun => self.parse_fun(),
            TokenKind::Return => self.parse_return(),
            TokenKind::Break => self.parse_break(),
            TokenKind::Continue => self.parse_continue(),
            // §12 error handling
            TokenKind::Ok => self.parse_err_ctor("'OK'", |v, s| Expr::Ok { value: v, span: s }),
            TokenKind::Err => self.parse_err_ctor("'ERR'", |v, s| Expr::Err { value: v, span: s }),
            TokenKind::Panic => {
                self.parse_err_ctor("'PANIC'", |v, s| Expr::Panic { value: v, span: s })
            }
            TokenKind::Try => self.parse_err_ctor("'TRY'", |v, s| Expr::Try { value: v, span: s }),
            // [v0.12.0 / R-4 · 审计 F-06] `IS_OK` / `IS_ERR` / `OR_DIE`
            // **不再是关键字**(规范 §1.4 的关键字表只有 15 个,它们不在其中;
            // 它们是附录 G 的**全局内建**)⇒ 词法层按普通标识符处理 ⇒
            // 这里**没有**它们的专门分支 ⇒ `IS_OK(x)` 走**通用调用路径**
            // (`Expr::Call { name: "IS_OK" }`),由**求值器在调用位置**按名字解析。
            //
            // ⇒ 连带效果:§3.5 的「遮蔽内建名」规则对它们**终于生效**
            //   (`LET(IS_OK, 1)` ⇒ `E0025`,开 `allow_builtin_shadow` ⇒ `W0030`)
            //   —— 此前它们在**词法层**就是关键字 ⇒ 报的是**语法错 `E0010`**,
            //   按码分流的工具(IDE / CI 门禁 / agent 自愈规则)会走错分支。
            //
            // ⚠ AST 侧的 `Expr::IsOk` / `Expr::IsErr` / `Expr::OrDie` **保留**
            //   (公开 API + AST 稳定性指纹),只是**解析器不再产出**它们。
            // v0.4 §7.6 pattern matching (macro-function, lexer-level keyword).
            TokenKind::Match => self.parse_match(),
            // §13 modules (single-directory subset; cross-dir/namespace is Phase 4)
            TokenKind::Import => self.parse_import(),
            TokenKind::Export => self.parse_export(),
            // Literals and composites
            TokenKind::Integer(_)
            | TokenKind::Float(_)
            | TokenKind::StringLit(_)
            // [项目扩展] 字节串字面量 `b"..."` ⇒ 在 `parse_literal` 里脱糖成
            // `ARRAY[INTEGER]`（无新类型、无新 AST 节点）。
            | TokenKind::BytesLit(_)
            | TokenKind::StrStart
            | TokenKind::True
            | TokenKind::False
            | TokenKind::Null
            | TokenKind::LBracket => self.parse_literal(),
            TokenKind::LParen => self.parse_paren_block(),
            // Identifiers OR operator tokens (in Call position)
            TokenKind::Ident(_) => self.parse_call_or_ident(),
            ref k if k.as_op_name().is_some() => self.parse_call_or_ident(),
            // §11.2 / §11.3: CLASS / NEW / THIS are keywords per §3.2
            // but at the parser layer they surface as ordinary function
            // calls (`CLASS("Rect", NULL, [...])`, `NEW("Rect")`,
            // `THIS`). The runtime / eval layer handles the semantics
            // (class table, instance binding, implicit-self). P3-011.
            TokenKind::Class | TokenKind::New | TokenKind::This => self.parse_call_or_ident(),
            // v0.8.1 D8-011: spec §1.4 — `MUT` 是上下文关键字,仅在
            // `LET` 之后的 modifier 槽位具有特殊含义。在 expr 位置
            // (var-ref / call arg / bare expression) 出现 MUT 时,
            // 当作普通标识符 `MUT` 处理 — 与 Class/New/This 同款。
            TokenKind::Mut => self.parse_call_or_ident(),
            _ => {
                let span = self.span_here();
                Err(self.err_at(
                    EC::E0010,
                    format!("expected expression, got {:?}", self.peek()),
                    span,
                ))
            }
        }
    }

    fn parse_let(&mut self) -> WlwlResult<Expr> {
        // v0.6 §3.1: dispatch on the first token after `LET`.
        //   `LET(x, ...)`            -> Expr::Let (legacy, unchanged)
        //   `LET MUT(x, ...)`        -> Expr::Let with mut_=true
        //   `LET([a, b], ...)`       -> Expr::LetPattern (array pattern)
        //   `LET(["k": v], ...)`     -> Expr::LetPattern (dict pattern)
        //   `LET(_, ...)`            -> Expr::LetPattern (wildcard)
        //   `LET(MUT, ...)`          -> Expr::Let { name: "MUT", mut_: false }  ← v0.8.1 D8-011
        //   `LET MUT(MUT, ...)`      -> Expr::Let { name: "MUT", mut_: true }
        // The grammar is `LET [MUT] '(' name | pattern [':'] type? ',' value ')'`.
        let (line, col, _, _) = self.span_here();
        self.expect_specific(EC::E0010, "'LET'")?;
        // v0.6 §3.1: optional `MUT` keyword between `LET` and `(`.
        let is_mut = if let TokenKind::Mut = self.peek() {
            self.advance();
            true
        } else {
            false
        };
        self.expect_specific(EC::E0011, "'('")?;
        match self.peek().clone() {
            TokenKind::LBracket | TokenKind::Ident(_) => {
                if is_mut && matches!(self.peek(), TokenKind::LBracket) {
                    // v0.6 §3.1: `LET MUT` only accepts a simple
                    // identifier; `[a, b]` patterns with `MUT` are
                    // rejected here so the surface syntax stays
                    // uniform with the runtime's single-cell model.
                    return Err(self.err_at(
                        EC::E0010,
                        "`LET MUT` does not accept destructuring patterns; use plain `LET` instead",
                        self.span_here(),
                    ));
                }
                // Pattern form: `[a, b]`, `["k": v]`, `[a, b, *rest]`,
                // or a bare `Ident` (the pattern parser maps `Ident`
                // to `Pattern::Ident`, which we then collapse to the
                // legacy `Expr::Let` at the end of this branch so the
                // 500+ existing tests and downstream consumers that
                // pattern-match on `Expr::Let` keep working).
                let pat = self.parse_pattern()?;
                let type_annotation = self.parse_type_annotation()?;
                self.expect_specific(EC::E0012, "','")?;
                let value = self.parse_expr()?;
                self.expect_specific(EC::E0011, "')'")?;
                let (_, _, line_end, col_end) = self.span_here();
                if let Pattern::Ident(name, _) = &pat {
                    return Ok(Expr::Let {
                        name: name.clone(),
                        mut_: is_mut,
                        type_annotation,
                        value: Box::new(value),
                        span: Span {
                            file: self.file.clone(),
                            line_start: line,
                            col_start: col,
                            line_end,
                            col_end,
                        },
                    });
                }
                Ok(Expr::LetPattern {
                    pattern: Box::new(pat),
                    mut_: false,
                    type_annotation,
                    value: Box::new(value),
                    span: Span {
                        file: self.file.clone(),
                        line_start: line,
                        col_start: col,
                        line_end,
                        col_end,
                    },
                })
            }
            // v0.8.1 D8-011: spec §1.4 — `MUT` 是上下文关键字,仅在
            // `LET` 之后的 modifier 槽位具有特殊含义;LET binding 槽位
            // (即 `(` 之后的第一个 token)不是 modifier 槽,该位置的
            // `MUT` 应当作普通标识符 `MUT` 处理。
            //
            //   `LET(MUT, "x")`          →  不可变绑定名 = "MUT"
            //   `LET MUT(MUT, 1)`        →  可变绑定名 = "MUT"
            //
            // 不影响 pattern 位置(MATCH / LET 解构等),那里 `MUT` 仍
            // 视作关键字 — 这是 spec §1.4 的"上下文"语义,不应并入
            // 全局放宽(否则会破坏现有 MATCH-arm-with-MUT 用例)。
            TokenKind::Mut => {
                self.advance(); // consume Mut
                let type_annotation = self.parse_type_annotation()?;
                self.expect_specific(EC::E0012, "','")?;
                let value = self.parse_expr()?;
                self.expect_specific(EC::E0011, "')'")?;
                let (_, _, line_end, col_end) = self.span_here();
                Ok(Expr::Let {
                    name: "MUT".to_string(),
                    mut_: is_mut,
                    type_annotation,
                    value: Box::new(value),
                    span: Span {
                        file: self.file.clone(),
                        line_start: line,
                        col_start: col,
                        line_end,
                        col_end,
                    },
                })
            }
            _ => {
                // Preserve the original error wording for things like
                // `LET(123, ...)` or `LET(+, ...)` so existing E0010
                // tests do not shift.
                let other = self.advance();
                Err(self.err_at(
                    EC::E0010,
                    format!("expected identifier in LET, got {:?}", other.kind),
                    other.span,
                ))
            }
        }
    }

    /// Parse a destructuring `Pattern` (v0.4 `Sec. 7.5`).
    ///
    /// Grammar (informal):
    /// ```text
    /// pattern         := ident | '_' | '[' entries ']'
    /// entries         := (pattern (',' pattern)*)?  (array)
    ///                  |  (kv (',' kv)*)?            (dict)
    /// kv              := literal ':' pattern
    /// ```
    ///
    /// Disambiguation: the first entry inside `[...]` decides array vs
    /// dict. Presence of `:` after the first sub-pattern makes it a dict
    /// (per `Sec. 7.5` array/dict literal convention).
    ///
    /// Patterns are checked at runtime (E0026); the parse-time path is
    /// strict and does not emit W0020.
    fn parse_pattern(&mut self) -> WlwlResult<Pattern> {
        let (line, col, _, _) = self.span_here();
        // Wildcard (`_` lexes as Ident("_")).
        if let TokenKind::Ident(s) = self.peek() {
            if s == "_" {
                let tok = self.advance();
                return Ok(Pattern::Wildcard(self.span_tuple_to_span(tok.span)));
            }
        }
        if let TokenKind::Ident(name) = self.peek().clone() {
            let tok = self.advance();
            return Ok(Pattern::Ident(name, self.span_tuple_to_span(tok.span)));
        }
        // v0.8.1 D8-011: spec §1.4 — MUT 在 pattern 位置(FUN 参数 /
        // LET 解构 / MATCH scrutinee) 当作普通标识符绑定名 `MUT`。
        if let TokenKind::Mut = self.peek() {
            let tok = self.advance();
            return Ok(Pattern::Ident(
                "MUT".into(),
                self.span_tuple_to_span(tok.span),
            ));
        }
        if let TokenKind::LBracket = self.peek() {
            return self.parse_pattern_array_or_dict(line, col);
        }
        // v0.4 Sec. 7.6: constructor pattern (OK(x) / ERR(e))
        if matches!(self.peek(), TokenKind::Ok | TokenKind::Err) {
            return self.parse_pattern_constructor(line, col);
        }
        // Literal: covers string / int / float / bool / null
        // keys in dict patterns (Sec. 7.5) and literal-only
        // patterns (used by MATCH Sec. 7.6).
        if let Some(lit) = match self.peek() {
            TokenKind::StringLit(s) => Some(Literal::String(s.clone())),
            TokenKind::Integer(n) => Some(Literal::Integer(*n)),
            TokenKind::Float(n) => Some(Literal::Float(*n)),
            TokenKind::True => Some(Literal::Boolean(true)),
            TokenKind::False => Some(Literal::Boolean(false)),
            TokenKind::Null => Some(Literal::Null),
            _ => None,
        } {
            let tok = self.advance();
            return Ok(Pattern::Literal(lit, self.span_tuple_to_span(tok.span)));
        }
        // [SR-026] 字节串字面量作模式。
        //
        // 依据:附录 A.2 的 `Literal = int_lit | hex_lit | float_lit | string_lit
        // | bytes_lit | "TRUE" | "FALSE" | "NULL"`,而 `Pattern = identifier |
        // "_" | Literal | ArrayPattern | DictPattern | …` ⇒ **`bytes_lit` 是合法
        // 的模式** ⇒ 修之前实现比附录**窄**(报 `E0010 expected pattern`),
        // 本条把它**补齐**(不是放宽)。
        //
        // 脱糖形状:§1.8 明写「字节串字面量在语法分析阶段脱糖成
        // `ARRAY[INTEGER]`(元素为各字节的整数值)」⇒ 模式位用**同形**的脱糖:
        // 元素是各字节整数的**字面量模式**的数组模式 ⇒ 匹配按 §7.2 的结构
        // 匹配 + §2.4 的数组深度相等(数字跨类型)走 ⇒ **逐字节**比,不另造口径。
        if let TokenKind::BytesLit(bytes) = self.peek().clone() {
            let tok = self.advance();
            let span = self.span_tuple_to_span(tok.span);
            return Ok(Self::bytes_pattern(&bytes, &span));
        }
        let tok = self.advance();
        Err(self.err_at(
            EC::E0010,
            format!("expected pattern, got {:?}", tok.kind),
            tok.span,
        ))
    }

    /// [SR-026] 字节串字面量 ⇒ **模式**读法(§1.8 的 `ARRAY[INTEGER]` 脱糖)。
    ///
    /// 见 `parse_pattern` 里那条依据:模式位用同形脱糖,元素是各字节整数的
    /// 字面量模式。
    fn bytes_pattern(bytes: &[u8], span: &Span) -> Pattern {
        Pattern::Array(
            bytes
                .iter()
                .map(|b| Pattern::Literal(Literal::Integer(i64::from(*b)), span.clone()))
                .collect(),
            None,
            span.clone(),
        )
    }

    /// [SR-026] 字节串字面量 ⇒ **表达式**读法(§1.8 的 `ARRAY[INTEGER]` 脱糖)。
    ///
    /// 与 `bytes_pattern` 是同一个脱糖的两种读法:附录 A.2 的 `DictPattern`
    /// 键是 `Expression`(不是模式)⇒ 键位要拿到的是**表达式**。
    fn bytes_expr(bytes: &[u8], span: &Span) -> Expr {
        Expr::Array {
            items: bytes
                .iter()
                .map(|b| Expr::Literal(Literal::Integer(i64::from(*b)), span.clone()))
                .collect(),
            span: span.clone(),
        }
    }

    /// Parse a `[ ... ]` pattern list. Disambiguates array vs dict by
    /// peeking for `:` after the first sub-pattern (a 1-token look-ahead
    /// is enough because the first sub-pattern is kept, not re-parsed, and
    /// converted to a key expression in the dict branch).
    fn parse_pattern_array_or_dict(&mut self, line: u32, col: u32) -> WlwlResult<Pattern> {
        self.expect_specific(EC::E0011, "'['")?;
        // Empty `[]` -- matches empty ARRAY.
        if matches!(self.peek(), TokenKind::RBracket) {
            self.advance();
            return Ok(Pattern::Array(
                Vec::new(),
                None,
                self.pattern_span(line, col),
            ));
        }
        // [SR-026] 首个槽位可能是字节串字面量:附录 A.2 的 `DictPattern` 键
        // 是 **表达式**(不是模式)⇒ 字节串在**键位**要拿到表达式读法,在
        // **元素位**要拿到模式读法 ⇒ 两种读法都先备好,见到 `:` 再定用哪个。
        let (first_pat, first_key_expr) = match self.peek().clone() {
            TokenKind::BytesLit(bytes) => {
                let tok = self.advance();
                let span = self.span_tuple_to_span(tok.span);
                (
                    Self::bytes_pattern(&bytes, &span),
                    Some(Self::bytes_expr(&bytes, &span)),
                )
            }
            _ => (self.parse_pattern()?, None),
        };
        if matches!(self.peek(), TokenKind::Colon) {
            // Dict pattern: the first slot is the key (a literal-like
            // pattern, or the expression reading of a bytes literal),
            // then `:` then sub-pattern.
            self.advance(); // ':'
            let first_sub = self.parse_pattern()?;
            let mut entries: Vec<(Expr, Pattern)> = Vec::new();
            let first_key = match first_key_expr {
                Some(e) => e,
                None => self.pattern_to_key_expr(&first_pat)?,
            };
            entries.push((first_key, first_sub));
            while matches!(self.peek(), TokenKind::Comma) {
                let comma = self.advance();
                // [SR-025] 附录 A.2 的 `DictPattern` 不接受尾逗号。
                if matches!(self.peek(), TokenKind::RBracket) {
                    return Err(self.err_trailing_comma("dictionary pattern", comma.span));
                }
                let k = self.parse_dict_key()?;
                self.expect_specific(EC::E0012, "':'")?;
                let vp = self.parse_pattern()?;
                entries.push((k, vp));
            }
            self.expect_specific(EC::E0011, "']'")?;
            return Ok(Pattern::Dict(entries, self.pattern_span(line, col)));
        }
        // Array pattern.
        let mut items: Vec<Pattern> = Vec::new();
        items.push(first_pat);
        let mut rest: Option<Box<Pattern>> = None;
        while matches!(self.peek(), TokenKind::Comma) {
            let comma = self.advance();
            // [SR-025] 附录 A.2 的 `ArrayPattern` 不接受尾逗号。
            if matches!(self.peek(), TokenKind::RBracket) {
                return Err(self.err_trailing_comma("array pattern", comma.span));
            }
            // `*rest` only allowed at the last position.
            if matches!(self.peek(), TokenKind::Star) {
                self.advance();
                let rp = self.parse_pattern()?;
                rest = Some(Box::new(rp));
                self.expect_specific(EC::E0011, "']'")?;
                return Ok(Pattern::Array(items, rest, self.pattern_span(line, col)));
            }
            let p = self.parse_pattern()?;
            items.push(p);
        }
        self.expect_specific(EC::E0011, "']'")?;
        Ok(Pattern::Array(items, rest, self.pattern_span(line, col)))
    }

    /// Build a `Span` covering `[ ... ]` for a pattern. The
    /// `line_end` / `col_end` here is a best-effort stop at the
    /// `]` position; downstream consumers use it only for error
    /// location, not for source recovery.
    /// Map a `TokenKind` to a `Literal` if it represents a literal
    /// value. Returns `None` for non-literal kinds. Used by
    /// `parse_pattern` to recognize string / bool / null keys in
    /// dict patterns (Sec. 7.5). Integer / float literal patterns
    /// are not supported in v0.4 LET destructuring; the value
    /// attached to a token kind does not survive a `peek` (only the
    /// kind does), so we conservatively skip them here. They may
    /// be added once the lexer exposes the numeric value alongside
    /// the kind, which MATCH (Sec. 7.6) will want anyway.
    fn pattern_span(&self, line: u32, col: u32) -> Span {
        let (_, _, line_end, col_end) = self.span_here();
        Span {
            file: self.file.clone(),
            line_start: line,
            col_start: col,
            line_end,
            col_end,
        }
    }

    /// 字典模式的**键**槽位。
    ///
    /// 附录 A.2 的 `DictPattern = "[" Expression ":" Pattern { "," Expression
    /// ":" Pattern } ]"` ⇒ 键是**表达式**;实现历来把它当「模式」解析再换回
    /// 表达式(`pattern_to_key_expr`),键因此只接受字面量类形态(§7.5)。
    ///
    /// [SR-026] 字节串字面量在键位要拿到**表达式**读法(§1.8 的
    /// `ARRAY[INTEGER]` 脱糖)⇒ 这里单独认它;其余键仍走
    /// `pattern_to_key_expr` ⇒ **不扩大**键位的接受面(除字节串外)。
    fn parse_dict_key(&mut self) -> WlwlResult<Expr> {
        if let TokenKind::BytesLit(bytes) = self.peek().clone() {
            let tok = self.advance();
            let span = self.span_tuple_to_span(tok.span);
            return Ok(Self::bytes_expr(&bytes, &span));
        }
        let p = self.parse_pattern()?;
        self.pattern_to_key_expr(&p)
    }

    /// Convert a pattern used as a dict-pattern key into the
    /// corresponding `Expr`. Per `Sec. 7.5` keys are literal; this
    /// accepts Ident (treated as string), Wildcard (E0010), nested
    /// Array/Dict (E0010), and Literal (1:1).
    fn pattern_to_key_expr(&self, p: &Pattern) -> WlwlResult<Expr> {
        match p {
            Pattern::Ident(s, span) => Ok(Expr::Literal(Literal::String(s.clone()), span.clone())),
            Pattern::Literal(lit, span) => Ok(Expr::Literal(lit.clone(), span.clone())),
            Pattern::Wildcard(span) => Err(self.err_at(
                EC::E0010,
                "wildcard `_` is not a valid dict-pattern key",
                (span.line_start, span.col_start, span.line_end, span.col_end),
            )),
            Pattern::Array(_, _, span) | Pattern::Dict(_, span) => Err(self.err_at(
                EC::E0010,
                "nested patterns are not valid dict-pattern keys",
                (span.line_start, span.col_start, span.line_end, span.col_end),
            )),
            Pattern::Constructor { name, span, .. } => Err(self.err_at(
                EC::E0010,
                format!(
                    "constructor pattern `{}` is not a valid dict-pattern key",
                    name
                ),
                (span.line_start, span.col_start, span.line_end, span.col_end),
            )),
        }
    }

    /// Parse an optional `':' Type` annotation.
    ///
    /// If the next token is not `:`, returns `Ok(None)`. Otherwise
    /// consumes the `:` and a balanced type expression (e.g.
    /// `INTEGER`, `ARRAY[INTEGER]`, `OK[ERR[STRING]]`). The raw text
    /// of the type expression is preserved -- Phase 3 does NOT check
    /// the type. This is per v0.3 `Sec. 2.4` which explicitly defers
    /// checking to a later phase.
    fn parse_type_annotation(&mut self) -> WlwlResult<Option<TypeAnnotation>> {
        if !matches!(self.peek(), TokenKind::Colon) {
            return Ok(None);
        }
        let (sl, sc, _, _) = self.span_here();
        self.advance(); // ':'
                        // Now consume a balanced type expression. Stop at top-level
                        // `,` or `)`. Allow nested brackets.
        let mut depth: i32 = 0;
        let mut pieces: Vec<String> = Vec::new();
        let mut last_span = (sl, sc, sl, sc);
        loop {
            let k = self.peek().clone();
            match &k {
                TokenKind::Eof => break,
                TokenKind::Comma if depth == 0 => break,
                TokenKind::RParen if depth <= 0 => break,
                TokenKind::RBracket if depth <= 0 => break,
                TokenKind::LParen | TokenKind::LBracket => {
                    depth += 1;
                    pieces.push(self.token_text(&k));
                }
                TokenKind::RParen | TokenKind::RBracket => {
                    depth -= 1;
                    pieces.push(self.token_text(&k));
                }
                _ => {
                    pieces.push(self.token_text(&k));
                }
            }
            last_span = self.span_here();
            self.advance();
        }
        if pieces.is_empty() {
            return Err(self.err_at(
                EC::E0010,
                "expected type expression after ':'",
                (sl, sc, sl, sc),
            ));
        }
        let text = pieces.join(" ");
        let expr = self.parse_type_expr_from_pieces(&pieces, sl, sc)?;
        let ann_span = Span {
            file: self.file.clone(),
            line_start: sl,
            col_start: sc,
            line_end: last_span.2,
            col_end: last_span.3,
        };
        Ok(Some(TypeAnnotation::new(expr, text, ann_span)))
    }

    /// Source-text representation of a token, used to build raw
    /// type-annotation strings. Returns "<tok>" for tokens we
    /// don't bother spelling out.
    fn token_text(&self, k: &TokenKind) -> String {
        match k {
            TokenKind::Ident(s) => s.clone(),
            TokenKind::Integer(n) => n.to_string(),
            TokenKind::Float(f) => f.to_string(),
            TokenKind::StringLit(s) => format!("\"{}\"", s),
            // [项目扩展] 字节串字面量：只用于类型注解的原文串里，
            // 打印成可读形式即可（`b"AB"`）。
            TokenKind::BytesLit(b) => {
                let printable: String = b
                    .iter()
                    .map(|x| {
                        if x.is_ascii_graphic() && *x != b'"' && *x != b'\\' {
                            *x as char
                        } else {
                            '?'
                        }
                    })
                    .collect();
                format!("b\"{printable}\"")
            }
            TokenKind::True => "TRUE".into(),
            TokenKind::False => "FALSE".into(),
            TokenKind::Null => "NULL".into(),
            TokenKind::Let => "LET".into(),
            TokenKind::Fun => "FUN".into(),
            TokenKind::Return => "RETURN".into(),
            TokenKind::If => "IF".into(),
            TokenKind::While => "WHILE".into(),
            TokenKind::For => "FOR".into(),
            TokenKind::Break => "BREAK".into(),
            TokenKind::Continue => "CONTINUE".into(),
            TokenKind::Class => "CLASS".into(),
            TokenKind::New => "NEW".into(),
            TokenKind::This => "THIS".into(),
            TokenKind::Ok => "OK".into(),
            TokenKind::Err => "ERR".into(),
            TokenKind::Panic => "PANIC".into(),
            TokenKind::Try => "TRY".into(),
            // [v0.12.0 / R-4] `IS_OK` / `IS_ERR` / `OR_DIE` 的 token 变体已删除
            // (它们不是关键字)⇒ 这里**没有**它们的条目。
            TokenKind::Import => "IMPORT".into(),
            TokenKind::Export => "EXPORT".into(),
            TokenKind::Match => "MATCH".into(),
            TokenKind::LParen => "(".into(),
            TokenKind::RParen => ")".into(),
            TokenKind::LBracket => "[".into(),
            TokenKind::RBracket => "]".into(),
            TokenKind::Comma => ",".into(),
            TokenKind::Semicolon => ";".into(),
            TokenKind::Colon => ":".into(),
            TokenKind::Dot => ".".into(),
            TokenKind::Plus => "+".into(),
            TokenKind::Minus => "-".into(),
            TokenKind::Star => "*".into(),
            TokenKind::Slash => "/".into(),
            TokenKind::Percent => "%".into(),
            TokenKind::EqEq => "==".into(),
            TokenKind::Eq => "=".into(),
            TokenKind::BangEq => "!=".into(),
            TokenKind::Lt => "<".into(),
            TokenKind::Gt => ">".into(),
            TokenKind::LtEq => "<=".into(),
            TokenKind::GtEq => ">=".into(),
            TokenKind::AmpAmp => "&&".into(),
            TokenKind::PipePipe => "||".into(),
            TokenKind::Bang => "!".into(),
            TokenKind::Not => "NOT".into(),
            TokenKind::Mut => "MUT".into(),
            TokenKind::StrStart => "${".into(),
            TokenKind::StrText(s) => format!("\"{}\"...", s),
            TokenKind::StrEnd => "\"".into(),
            TokenKind::Eof => "<eof>".into(),
        }
    }

    // ── §7 Control flow ──────────────────────────────────────────────

    fn parse_if(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        self.expect_specific(EC::E0010, "'IF'")?;
        self.expect_specific(EC::E0011, "'('")?;
        let cond = self.parse_expr()?;
        self.expect_specific(EC::E0012, "','")?;
        // The branches may be multi-statement blocks; parse them as
        // such (terminated by the closing `)` of the IF, or a `,` for
        // the else branch).
        let then_branch = self.parse_block(true)?;
        let else_branch = if matches!(self.peek(), TokenKind::Comma) {
            self.advance();
            Some(Box::new(self.parse_block(true)?))
        } else {
            None
        };
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(Expr::If {
            cond: Box::new(cond),
            then_branch: Box::new(then_branch),
            else_branch,
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    fn parse_while(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        self.expect_specific(EC::E0010, "'WHILE'")?;
        self.expect_specific(EC::E0011, "'('")?;
        let cond = self.parse_expr()?;
        self.expect_specific(EC::E0012, "','")?;
        // Body is a block (terminated by the closing `)` of WHILE).
        let body = self.parse_block(true)?;
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(Expr::While {
            cond: Box::new(cond),
            body: Box::new(body),
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    fn parse_for(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        self.expect_specific(EC::E0010, "'FOR'")?;
        self.expect_specific(EC::E0011, "'('")?;
        let var = match self.advance() {
            Token {
                kind: TokenKind::Ident(s),
                ..
            } => s,
            other => {
                return Err(self.err_at(
                    EC::E0010,
                    format!("expected identifier in FOR, got {:?}", other.kind),
                    other.span,
                ));
            }
        };
        self.expect_specific(EC::E0012, "','")?;
        let iter = self.parse_expr()?;
        self.expect_specific(EC::E0012, "','")?;
        // Body is a block (terminated by the closing `)` of FOR).
        let body = self.parse_block(true)?;
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(Expr::For {
            var,
            iter: Box::new(iter),
            body: Box::new(body),
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    fn parse_fun(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        self.expect_specific(EC::E0010, "'FUN'")?;
        self.expect_specific(EC::E0011, "'('")?;

        // §8.2 (P3-011): FUN can be either `FUN((params), body)`
        // (anonymous) or `FUN(name(params), body)` (named). We peek
        // after the first `(`: if it's another `(`, we're anonymous;
        // if it's an identifier, we consume the name and expect a
        // second `(` before the parameter list.
        let name = if matches!(self.peek(), TokenKind::LParen) {
            // Anonymous form: FUN((params), body) — consume the
            // parameter-list left paren.
            self.advance();
            None
        } else if let Token {
            kind: TokenKind::Ident(s),
            ..
        } = self.advance()
        {
            // Named form: FUN(name(params), body) — the next token
            // must be the parameter-list left paren.
            self.expect_specific(EC::E0011, "'('")?;
            Some(s)
        } else {
            return Err(self.err_at(
                EC::E0010,
                "FUN body must start with `(` (anonymous) or an identifier (named)",
                self.span_here(),
            ));
        };

        // Parameter list: zero or more entries separated by commas.
        // Each entry may be:
        //   name                  (required positional)
        //   name: Type            (type annotation, §2.4)
        //   name = expr           (default value, §8.2 — P3-011)
        //   *name                 (rest/varargs tail, §8.2 — P3-011)
        let mut params = Vec::new();
        // §5.2 形参表:`*name`「只**可以**出现在末位」。
        //
        // ⚠ 这条必须在**解析期**强制,不能指望求值器兜住:形参一旦收进
        // `params`,两种违规写法都会被**静默**吃掉 ——
        // ① `*rest` 不在末位 ⇒ 求值器的 `has_rest` 判据是「**最后一个**形参
        //    是 rest」,于是 `*rest` 被当成普通形参,多出来的实参触发
        //    E0022(说的是元数,不是「形参表写错了」);
        // ② 两个 rest ⇒ 绑定循环碰到第一个 rest 就 `break`,第二个**永远绑不上**,
        //    函数体里那个名字变成未定义名,错误一路推迟到运行期才炸成 E0020。
        // 两条都在**运行期**报一条**别的原因**的错 ⇒ 缺陷形态不可接受。
        //
        // 模式侧(`parse_pattern`)早就强制了同一条约束(数组模式的 `*rest`
        // 后面必须紧跟 `]`),这里补上形参侧 ⇒ 两侧行为一致。
        let mut seen_rest = false;
        if !matches!(self.peek(), TokenKind::RParen) {
            loop {
                let is_rest = if matches!(self.peek(), TokenKind::Star) {
                    self.advance(); // '*'
                    true
                } else {
                    false
                };
                // 上一个形参已经是 `*name`,而这里还有形参 ⇒ 违反「只可以出现在末位」。
                //
                // ⚠ 尾逗号(`FUN((*rest,), …)`)不算「末位违规」:它是「形参名」
                // 那条既有诊断的活,别在这里抢它的场。
                if seen_rest
                    && (is_rest || matches!(self.peek(), TokenKind::Ident(_) | TokenKind::Mut))
                {
                    return Err(self.err_at(
                        EC::E0010,
                        "a rest parameter (`*name`) may only appear as the last parameter",
                        self.span_here(),
                    ));
                }
                let (pname, pspan) = match self.advance() {
                    Token {
                        kind: TokenKind::Ident(s),
                        span,
                    } => (s, span),
                    // v0.8.1 D8-011: spec §1.4 — FUN 参数位置的 MUT
                    // 当作普通参数名 `MUT`。
                    Token {
                        kind: TokenKind::Mut,
                        span,
                    } => ("MUT".to_string(), span),
                    other => {
                        return Err(self.err_at(
                            EC::E0010,
                            format!("expected parameter name, got {:?}", other.kind),
                            other.span,
                        ));
                    }
                };
                let type_annotation = self.parse_type_annotation()?;
                let default_expr = if matches!(self.peek(), TokenKind::Eq) {
                    self.advance(); // '='
                    Some(Box::new(self.parse_expr()?))
                } else {
                    None
                };
                let param_span = Span {
                    file: self.file.clone(),
                    line_start: pspan.0,
                    col_start: pspan.1,
                    line_end: pspan.2,
                    col_end: pspan.3,
                };
                params.push(FunParam {
                    name: pname,
                    type_annotation,
                    default_expr,
                    is_rest,
                    span: param_span,
                });
                if is_rest {
                    seen_rest = true;
                }
                if matches!(self.peek(), TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
        }
        self.expect_specific(EC::E0011, "')'")?;

        // v0.3 Sec. 2.4: optional return type annotation on FUN.
        let return_type = self.parse_type_annotation()?;
        self.expect_specific(EC::E0012, "','")?;

        // The body is a block — it may contain multiple statements
        // separated by `;`. We use `parse_block(true)` so that the
        // block terminates at the closing `)` of the FUN call.
        let body = self.parse_block(true)?;
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(Expr::Fun {
            name,
            params,
            return_type,
            body: Box::new(body),
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    fn parse_return(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        self.expect_specific(EC::E0010, "'RETURN'")?;
        self.expect_specific(EC::E0011, "'('")?;
        let value = if matches!(self.peek(), TokenKind::RParen) {
            None
        } else {
            Some(Box::new(self.parse_expr()?))
        };
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(Expr::Return {
            value,
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    fn parse_break(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        self.expect_specific(EC::E0010, "'BREAK'")?;
        self.expect_specific(EC::E0011, "'('")?;
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(Expr::Break {
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    fn parse_continue(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        self.expect_specific(EC::E0010, "'CONTINUE'")?;
        self.expect_specific(EC::E0011, "'('")?;
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(Expr::Continue {
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    // ── §12 Error handling constructors ──────────────────────────────
    //
    // All §12 single-arg constructors share the same shape:
    //   `KW '(' expr ')'`
    // so we factor it out.
    //
    // [v0.12.0 / R-4] `OR_DIE` **不再是关键字** ⇒ 它走通用调用路径 ⇒ 这里
    // **没有**它的两参构造分支(此前是 `parse_or_die`)。它的求值语义在
    // `wlwl-eval` 的 `builtin_unwrap_or_compat`(与 `UNWRAP_OR` 同款 + `W0051`)。

    fn parse_err_ctor<F>(&mut self, kw: &str, ctor: F) -> WlwlResult<Expr>
    where
        F: FnOnce(Box<Expr>, Span) -> Expr,
    {
        let (line, col, _, _) = self.span_here();
        self.expect_specific(EC::E0010, kw)?;
        self.expect_specific(EC::E0011, "'('")?;
        let value = self.parse_expr()?;
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        let span = Span {
            file: self.file.clone(),
            line_start: line,
            col_start: col,
            line_end,
            col_end,
        };
        Ok(ctor(Box::new(value), span))
    }

    // ---- v0.4 Sec. 7.6: MATCH(pattern matching) -------------------------

    fn parse_match(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        self.expect_specific(EC::E0010, "'MATCH'")?;
        self.expect_specific(EC::E0011, "'('")?;
        let value = self.parse_expr()?;
        self.expect_specific(EC::E0012, "','")?;
        let clauses = self.parse_match_clauses()?;
        // Spec 7.6: default may be omitted; in that case it defaults
        // to the NULL literal. We always materialize a concrete Expr
        // here so the eval side can stay total.
        // Snapshot the current token position *before* the optional
        // default arm so the synthetic NULL literal (used when
        // the source omits the default per spec 7.6) gets a
        // sane span. The next token is either Comma (default
        // follows) or RParen (default omitted) -- both are fine
        // anchor points for the synthesized NULL.
        let (line_end, _, _, _) = self.span_here();
        let (_, _, _, col_end) = self.span_here();
        let default = if matches!(self.peek(), TokenKind::Comma) {
            self.advance();
            (Box::new(self.parse_expr()?), false)
        } else {
            (
                Box::new(Expr::Literal(
                    Literal::Null,
                    Span {
                        file: self.file.clone(),
                        line_start: line,
                        col_start: col,
                        line_end,
                        col_end,
                    },
                )),
                // v0.10 Step 8:记住「这个 NULL 是我们替作者补的」。
                // 编译期 MATCH 穷尽性检查靠它区分「作者兜了底」与
                // 「作者漏了分支,静默拿到 NULL」——后者才是要报的那种。
                true,
            )
        };
        self.expect_specific(EC::E0011, "\')\'")?;
        Ok(Expr::Match {
            value: Box::new(value),
            clauses,
            default: default.0,
            default_synthetic: default.1,
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    fn parse_match_clauses(&mut self) -> WlwlResult<Vec<MatchClause>> {
        self.expect_specific(EC::E0011, "'['")?;
        let mut clauses: Vec<MatchClause> = Vec::new();
        if !matches!(self.peek(), TokenKind::RBracket) {
            loop {
                clauses.push(self.parse_match_clause()?);
                if matches!(self.peek(), TokenKind::Comma) {
                    let comma = self.advance();
                    // [SR-025] 附录 A.2 的 `ClauseArray = "[" [ Clause { ","
                    // Clause } ] "]"` 不接受尾逗号。
                    if matches!(self.peek(), TokenKind::RBracket) {
                        return Err(self.err_trailing_comma("MATCH clause list", comma.span));
                    }
                } else {
                    break;
                }
            }
        }
        self.expect_specific(EC::E0011, "']'")?;
        Ok(clauses)
    }

    fn parse_match_clause(&mut self) -> WlwlResult<MatchClause> {
        let (line, col, _, _) = self.span_here();
        self.expect_specific(EC::E0011, "'['")?;
        let pattern = self.parse_pattern()?;
        self.expect_specific(EC::E0012, "','")?;
        let body = self.parse_expr()?;
        self.expect_specific(EC::E0011, "']'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(MatchClause {
            pattern,
            body: Box::new(body),
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    fn parse_pattern_constructor(&mut self, line: u32, col: u32) -> WlwlResult<Pattern> {
        // Consume the OK / ERR keyword token (it has already been
        // recognized as a TokenKind::Ok / TokenKind::Err via the
        // dispatch in parse_pattern).
        let name = match self.advance() {
            Token {
                kind: TokenKind::Ok,
                ..
            } => "OK",
            Token {
                kind: TokenKind::Err,
                ..
            } => "ERR",
            other => {
                return Err(self.err_at(
                    EC::E0010,
                    format!("expected constructor name OK or ERR, got {:?}", other.kind),
                    other.span,
                ));
            }
        };
        self.expect_specific(EC::E0011, "'('")?;
        let inner = self.parse_pattern()?;
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(Pattern::Constructor {
            name: name.to_string(),
            inner: Box::new(inner),
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    // ── §13 Modules (subset) ─────────────────────────────────────────

    fn parse_import(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        // [F-09 / v0.12.0 R-5] `ModuleDecl` 只出现在**模块顶层**(规范附录 A.2)
        // ⇒ 嵌套位置上的 `IMPORT` 是**非法**的。判据与诊断码与 `parse_export`
        // **同款**(同一个 `module_top` 闸门、同一个 `E0010`、同一句「只在模块
        // 顶层」的措辞)⇒ `IMPORT` / `EXPORT` / `SEALED` 三者的位置口径**一致**。
        //
        // 修之前这里**不看位置**:嵌套的 `IMPORT` 被当成一条普通表达式接受,
        // 求值时**真的执行**(导入 + 绑定)⇒ 与 `EXPORT` 的「静默无效」相比是
        // 另一种不一致(同一个 `ModuleDecl` 家族,三种行为)。
        //
        // ⚠ 这条闸门曾被仓内一处**依赖**挡住:`wlwl-types` 的
        //   `imports_nested_in_blocks_are_still_checked` 用例断言「嵌套 IMPORT
        //   能解析」⇒ 那条用例的载体是**非法程序**,已随本闸门改写(见该文件)。
        if !self.module_top {
            return Err(self.err_at(
                EC::E0010,
                "'IMPORT' is only allowed at module top level",
                (line, col, line, col),
            ));
        }
        self.expect_specific(EC::E0010, "'IMPORT'")?;
        self.expect_specific(EC::E0011, "'('")?;
        // path: must be a string literal
        let path = match self.advance() {
            Token {
                kind: TokenKind::StringLit(s),
                ..
            } => s,
            other => {
                return Err(self.err_at(
                    EC::E0043,
                    format!("IMPORT path must be a string literal, got {:?}", other.kind),
                    other.span,
                ));
            }
        };
        // Phase 4 batch 2: the parser now accepts any non-empty
        // string literal as an IMPORT path. Resolution is entirely
        // the `ModuleLoader::load` job: it dispatches `wlwl:std.X`
        // to the std registry, `<ns>:<name>` to the project
        // manifest, `./` / `../` to the file system relative to
        // the importing module, and bare names to the same
        // directory / project root. Surface-level path errors
        // (empty / whitespace-only) still fail here with E0043.
        if path.is_empty() {
            return Err(self.err_at(
                EC::E0043,
                "IMPORT path is empty".to_string(),
                (line, col, line, col),
            ));
        }
        self.expect_specific(EC::E0012, "','")?;
        let names = self.parse_import_name_list("'IMPORT'")?;
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(Expr::Import {
            path,
            names,
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    fn parse_export(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        // [F-09 / v0.12.0 R-5] `ModuleDecl` 只出现在**模块顶层**
        // (规范附录 A.2:「`ModuleDecl`(§9.1 / §9.2)只出现在模块顶层,不作为
        // `Expression`」)⇒ 嵌套位置上的 `EXPORT` 是**非法**的。
        //
        // 修之前这里**不看位置**:`LET(x, (EXPORT(["b"])))` 被当成一条普通
        // 表达式接受,求值时 `eval_export` 只查绑定、导出面由模块加载收尾时
        // 另算 ⇒ **零诊断、退出码 0、模块对外什么都没导出**,消费方
        // `IMPORT` 时才炸 `E0023`(错误信息还指向**消费方**)。这是典型的
        // 「失败不可见」陷阱(§8「失败可见」)。
        //
        // 判据复用 `SEALED` 已有的模块顶层闸门(`self.module_top`,置位见
        // `parse_block`):程序入口的 `parse_block(false)` 置真,任何嵌套块
        // (`IF` 分支、函数体、`(...)` 括号序列)置假。
        //
        // 诊断码取 `E0010`(`expected expression`):这条错误是**解析期**判定的
        // (⇒ 退出码 3 = 解析失败,规范 §11.4),而 `ModuleDecl` 按附录 A.2
        // **不作为 `Expression`** ⇒ 此处期望的是表达式、拿到的却是一条模块
        // 声明。
        //
        // ⚠ `E0012` 的含义是「期望 `,`」(建议语是「missing `,` between
        // arguments」),与本情形无关;`E0014` 是**求值期**的位置错
        // (`RETURN`/`BREAK`/`CONTINUE` 放错地方),退出码 1,而这里是**源文件
        // 本身不合法**。
        if !self.module_top {
            return Err(self.err_at(
                EC::E0010,
                "'EXPORT' is only allowed at module top level",
                (line, col, line, col),
            ));
        }
        self.expect_specific(EC::E0010, "'EXPORT'")?;
        self.expect_specific(EC::E0011, "'('")?;
        let names = self.parse_import_name_list("'EXPORT'")?;
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(Expr::Export {
            names,
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    /// `SEALED([...])` —— v0.10 Step 6 (build plan §4.2 C2, 决策 D-3)。
    ///
    /// 决策 D-3 定的形式是「前缀调用 / 模块头声明」,所以 `SEALED` 在
    /// lexer 层**仍然只是普通标识符**(`TokenKind::Ident`):spec §1.4 的
    /// 关键字表与 §12 保留形式都零扩张。本函数只负责吃掉名字列表 ——
    /// 与 `parse_export` 的尾巴完全同构,连文法都是同一份
    /// `parse_import_name_list`(字符串 / 裸标识符 / `"原名": "别名"`)。
    ///
    /// `SEALED` 标识符已由调用方(`parse_call_or_ident`)**消费掉**,
    /// 所以这里从 `'('` 开始。
    fn parse_sealed(&mut self, line: u32, col: u32) -> WlwlResult<Expr> {
        self.expect_specific(EC::E0011, "'('")?;
        let names = self.parse_import_name_list("'SEALED'")?;
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        Ok(Expr::Sealed {
            names,
            span: Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end,
                col_end,
            },
        })
    }

    /// Parse a list of `name` or `"name": "alias"` entries inside `[...]`.
    /// Used by `IMPORT`, `EXPORT` and `SEALED`.
    fn parse_import_name_list(&mut self, ctx: &str) -> WlwlResult<Vec<ImportName>> {
        self.expect_specific(EC::E0011, "'['")?;
        let mut names = Vec::new();
        if !matches!(self.peek(), TokenKind::RBracket) {
            loop {
                let (nline, ncol, _, _) = self.span_here();
                let name_tok = self.advance();
                // v0.3 §13.3: name-list entries are STRING LITERALS in
                // both the simple form `["add", "PI"]` and the rename
                // form `["add": "math_add"]`. We also accept a bare
                // identifier as a convenience (it has the same effect
                // as the equivalent string).
                let name = match name_tok.kind {
                    TokenKind::StringLit(s) => s,
                    TokenKind::Ident(s) => s,
                    other => {
                        return Err(self.err_at(
                            EC::E0010,
                            format!(
                                "expected identifier or string in name list, got {:?}",
                                other
                            ),
                            name_tok.span,
                        ));
                    }
                };
                let alias = if matches!(self.peek(), TokenKind::Colon) {
                    self.advance();
                    match self.advance() {
                        Token {
                            kind: TokenKind::StringLit(s),
                            ..
                        } => Some(s),
                        Token {
                            kind: TokenKind::Ident(s),
                            ..
                        } => Some(s),
                        other => {
                            return Err(self.err_at(
                                EC::E0010,
                                format!("expected string alias, got {:?}", other.kind),
                                other.span,
                            ));
                        }
                    }
                } else {
                    None
                };
                let (_, _, nle, nce) = self.span_here();
                names.push(ImportName {
                    name,
                    alias,
                    span: Span {
                        file: self.file.clone(),
                        line_start: nline,
                        col_start: ncol,
                        line_end: nle,
                        col_end: nce,
                    },
                });
                if matches!(self.peek(), TokenKind::Comma) {
                    let comma = self.advance();
                    // [SR-025] 附录 A.2 的 `name_array = "[" [ NameItem { ","
                    // NameItem } ] "]"` 不接受尾逗号。
                    //
                    // ⚠ 修之前这里**已经**拒(报 `E0010 expected identifier or
                    // string in name list`)⇒ 本条把**诊断码**对齐到族内其它
                    // 四处的 `E0012`(接受面不变,码变)。
                    if matches!(self.peek(), TokenKind::RBracket) {
                        return Err(
                            self.err_trailing_comma(&format!("{ctx} name list"), comma.span)
                        );
                    }
                } else {
                    break;
                }
            }
        }
        self.expect_specific(EC::E0011, "']'")?;
        Ok(names)
    }

    // ── §5 / §8.3 Call / operator-named call ────────────────────────

    fn parse_call_or_ident(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        let t = self.advance();
        // Either an identifier or an operator token (treated as a function name).
        // §11.2 / §11.3: CLASS, NEW, THIS are §3.2 keywords but at the parser
        // layer they surface as ordinary function calls — see also the
        // dispatch in `parse_expr`. P3-011.
        let name = match t.kind {
            TokenKind::Ident(s) => s,
            TokenKind::Class => "CLASS".to_string(),
            TokenKind::New => "NEW".to_string(),
            TokenKind::This => "THIS".to_string(),
            // v0.8.1 D8-011: spec §1.4 — MUT 在非 modifier 位置当作
            // 普通标识符解析。
            TokenKind::Mut => "MUT".to_string(),
            // Phase B9 (spec §3.4): `NOT` is the v0.4 canonical
            // keyword for logical negation. Lexed as a keyword (not
            // an ident) so the parser dispatch is in lock-step with
            // IF/WHILE/TRY/MATCH. The single-char `!` token is still
            // mapped to "!" below via `as_op_name`; eval-side keeps
            // two distinct dispatch entries ("!" emits W0054, "NOT"
            // does not — see `wlwl_eval::resolve_builtin`).
            TokenKind::Not => "NOT".to_string(),
            ref k => match k.as_op_name() {
                Some(op) => op.to_string(),
                None => {
                    return Err(self.err_at(
                        EC::E0010,
                        format!("expected identifier or operator, got {:?}", t.kind),
                        t.span,
                    ));
                }
            },
        };

        // v0.10 Step 6 (build plan §4.2 C2 / decision D-3):
        // `SEALED([...])` is a module-header declaration written in
        // prefix-call form. Recognizing it *here* — after the name is
        // known, before generic argument parsing — keeps `SEALED` an
        // ordinary identifier at the lexer (spec §1.4 keyword table
        // unchanged, §12 reserved forms stay empty) while giving the
        // declaration its own AST node. A bare `SEALED` (no `(`) is
        // still a plain variable reference.
        //
        // [REVIEW P0-3] Being an *identifier* is exactly the hazard: a v0.9
        // program may legally define its own `SEALED` function. Two
        // mechanisms keep that working:
        //
        // 1. **Three-token lookahead.** `SealedDecl = "SEALED" "("
        //    name_array ")"` and `name_array` always starts with `[`
        //    (spec appendix A; `parse_import_name_list` opens with
        //    `expect_specific(E0011, "'['")`). So `SEALED (` followed by
        //    anything other than `[` cannot be a declaration and falls
        //    straight through to the ordinary call path — no error, no
        //    backtracking.
        // 2. **Rewind-on-failure.** `SEALED([1, 2, 3])` passes the lookahead
        //    yet is still a call (an array literal, not a name list), so
        //    the declaration attempt is retried as a call. Before this,
        //    such programs died with `E0011 expected '['` /
        //    `E0010 expected identifier or string in name list`, breaking
        //    the release promise that every v0.9 program behaves the same
        //    by default.
        //
        // The one shape that stays inherently ambiguous is
        // `SEALED(<name-list>)` — a call whose single argument is a list
        // of strings/identifiers. That is the price of declaring it in
        // identifier form rather than as a keyword, and it is now stated
        // in spec §9.1 instead of being a silent trap.
        // [v0.10.1 / R10-021] 位置校验:spec §9.1 明写「`ModuleDecl` 只
        // 出现在模块顶层,不作为 `Expression`」。
        //
        // 修之前这里**不看位置**,所以 `PRINT(SEALED(["x"]))` 与
        // `LET(v, SEALED(["x"]))` 都被当成模块声明接受,求值为 `NULL` ——
        // 实测 rc=0,程序里那条声明凭空消失。
        //
        // 收紧的是**位置**约束而不是**语法**约束,所以不破坏 c0d8652 定的
        // 「没有任何 `SEALED` 形态会让 parser 硬失败」:不在声明位就回退成
        // 普通调用(与解析失败时同一条回退路径),不变式仍是
        // 「要么是声明,要么是普通调用」。
        //
        // 「声明位」的判据是**后面紧跟语句终止符**(`;` 或文件末尾):
        // 一条模块声明自己占一条语句,后面不会再有别的 token。这一条把
        // 实参位、逗号后、函数体内部全部排除,而且**不需要任何解析器状态** ——
        // 每个构造都自带自己的实参表,给它们逐个加深度记账既漏得掉又难维护。
        //   PRINT(SEALED([...]))   → 后面是 `)` → 回退
        //   LET(v, SEALED([...]))   → 后面是 `)` → 回退
        //   IF(c, SEALED([...]), 0) → 后面是 `,` → 回退
        //   SEALED([...]);          → 后面是 `;` → 声明
        //   SEALED([...])           → 文件末尾 → 声明
        if self.module_top
            && name == "SEALED"
            && matches!(self.peek(), TokenKind::LParen)
            && matches!(self.peek_at(1), TokenKind::LBracket)
        {
            let rewind = self.pos;
            // 判据在**解析成功之后**才算:那一刻 `peek()` 才是 `SEALED(...)`
            // 后面那个 token。提前算的话看到的还是 `(` —— 声明自己也会被拒。
            match self.parse_sealed(line, col) {
                Ok(sealed) if matches!(self.peek(), TokenKind::Semicolon | TokenKind::Eof) => {
                    return Ok(sealed);
                }
                _ => self.pos = rewind,
            }
        }

        // Parse the head (variable reference or function call).
        let mut base: Expr = if matches!(self.peek(), TokenKind::LParen) {
            // Function call: name(args)
            self.advance(); // '('
            let mut args = Vec::new();
            if !matches!(self.peek(), TokenKind::RParen) {
                loop {
                    args.push(self.parse_expr()?);
                    if matches!(self.peek(), TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
            }
            self.expect_specific(EC::E0011, "')'")?;
            let (_, _, line_end, col_end) = self.span_here();
            Expr::Call {
                name,
                args,
                span: Span {
                    file: self.file.clone(),
                    line_start: line,
                    col_start: col,
                    line_end,
                    col_end,
                },
            }
        } else {
            // Variable reference
            Expr::Var(
                name,
                Span {
                    file: self.file.clone(),
                    line_start: line,
                    col_start: col,
                    line_end: t.span.2,
                    col_end: t.span.3,
                },
            )
        };

        // §11.4 chain sugar: a.b / a.b(args) / a.b.c(args).
        //
        // `a.b`        desugars to  GET_PROP(a, "b")
        // `a.b(args)`  desugars to  CALL_METHOD(a, "b", args...)
        //
        // These are pure syntax sugar per the spec; the AST stays in
        // Expr::Call form so the runtime can keep treating the receiver
        // and the method/member as ordinary function calls. P3-011.
        //
        // Phase I1 (spec §10.1): postfix index sugar on the same chain.
        //
        // `a[i]`      desugars to  INDEX_GET(a, i)
        // `a[i] = v`  desugars to  INDEX_SET(a, i, v)
        //
        // Postfix chain sugar is delegated to `apply_postfix_loop` so the
        // same logic can run on identifier heads AND on array/dict literals
        // (v0.8 §2.4 / D8-004: literal subscripts now allowed).
        base = self.apply_postfix_loop(base, line, col)?;

        Ok(base)
    }

    /// Postfix chain sugar applied to any expression:
    /// - `e[i]`     desugars to  INDEX_GET(e, i)
    /// - `e[i] = v` desugars to  INDEX_SET(e, i, v)
    /// - `e.f`      desugars to  GET_PROP(e, "f")
    /// - `e.f(args)` desugars to  CALL_METHOD(e, "f", args...)
    ///
    /// Returns updated `base` after consuming all postfix tokens.
    /// `line` / `col` are the start of the original expression for
    /// span attribution.
    ///
    /// Used by both `parse_call_or_ident` (identifier / call heads) and
    /// `parse_array_or_dict` (array / dict literals — v0.8 §2.4 D8-004).
    /// Chains mix freely (`a[0].b`, `a.b[0][1]`, `[1,2,3][0][1]`).
    fn apply_postfix_loop(&mut self, mut base: Expr, line: u32, col: u32) -> WlwlResult<Expr> {
        loop {
            if matches!(self.peek(), TokenKind::LBracket) {
                self.advance(); // '['
                let idx = self.parse_expr()?;
                self.expect_specific(EC::E0011, "']'")?;
                if matches!(self.peek(), TokenKind::Eq) {
                    // Write sugar: a[i] = v  ->  INDEX_SET(a, i, v).
                    // A bare `=` after `]` is otherwise a syntax error,
                    // so consuming it here is unambiguous. (Default
                    // parameters are consumed inside `parse_fun` and
                    // never reach this postfix loop.)
                    self.advance(); // '='
                    let val = self.parse_expr()?;
                    let (_, _, le, ce) = self.span_here();
                    base = Expr::Call {
                        name: "INDEX_SET".to_string(),
                        args: vec![base, idx, val],
                        span: Span {
                            file: self.file.clone(),
                            line_start: line,
                            col_start: col,
                            line_end: le,
                            col_end: ce,
                        },
                    };
                } else {
                    // Read sugar: a[i]  ->  INDEX_GET(a, i).
                    let (_, _, le, ce) = self.span_here();
                    base = Expr::Call {
                        name: "INDEX_GET".to_string(),
                        args: vec![base, idx],
                        span: Span {
                            file: self.file.clone(),
                            line_start: line,
                            col_start: col,
                            line_end: le,
                            col_end: ce,
                        },
                    };
                }
                continue;
            }
            if !matches!(self.peek(), TokenKind::Dot) {
                break;
            }
            self.advance(); // '.'
                            // The name right after `.` must be an identifier (per §3.1).
            let field = match self.advance() {
                Token {
                    kind: TokenKind::Ident(s),
                    span,
                } => (s, span),
                other => {
                    return Err(self.err_at(
                        EC::E0010,
                        format!("expected identifier after '.', got {:?}", other.kind),
                        other.span,
                    ));
                }
            };
            let (field_name, field_span) = field;
            // Property name as a string literal in the desugared form.
            let field_lit = Expr::Literal(
                Literal::String(field_name),
                Span {
                    file: self.file.clone(),
                    line_start: field_span.0,
                    col_start: field_span.1,
                    line_end: field_span.2,
                    col_end: field_span.3,
                },
            );

            if matches!(self.peek(), TokenKind::LParen) {
                // Method call: a.b(args)
                self.advance(); // '('
                let mut method_args = Vec::new();
                if !matches!(self.peek(), TokenKind::RParen) {
                    loop {
                        method_args.push(self.parse_expr()?);
                        if matches!(self.peek(), TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                }
                self.expect_specific(EC::E0011, "')'")?;
                let (_, _, le, ce) = self.span_here();
                // Build CALL_METHOD(receiver, "name", arg1, arg2, ...)
                let mut all_args = Vec::with_capacity(2 + method_args.len());
                all_args.push(base);
                all_args.push(field_lit);
                all_args.extend(method_args);
                base = Expr::Call {
                    name: "CALL_METHOD".to_string(),
                    args: all_args,
                    span: Span {
                        file: self.file.clone(),
                        line_start: line,
                        col_start: col,
                        line_end: le,
                        col_end: ce,
                    },
                };
            } else {
                // Property access: a.b  ->  GET_PROP(a, "b")
                let (_, _, le, ce) = self.span_here();
                base = Expr::Call {
                    name: "GET_PROP".to_string(),
                    args: vec![base, field_lit],
                    span: Span {
                        file: self.file.clone(),
                        line_start: line,
                        col_start: col,
                        line_end: le,
                        col_end: ce,
                    },
                };
            }
        }

        Ok(base)
    }

    // ── §4 / §10 Literals ──────────────────────────────────────────

    fn parse_literal(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        let t = self.advance();
        // Detect StringLit before the match consumes t.kind — needed
        // to decide whether apply_postfix_loop runs after literal
        // construction (D8-012; see comment below).
        let is_string_lit = matches!(t.kind, TokenKind::StringLit(_));
        let lit = match t.kind {
            TokenKind::Integer(v) => Literal::Integer(v),
            TokenKind::Float(v) => Literal::Float(v),
            TokenKind::StringLit(s) => Literal::String(s),
            TokenKind::True => Literal::Boolean(true),
            TokenKind::False => Literal::Boolean(false),
            TokenKind::Null => Literal::Null,
            TokenKind::LBracket => {
                return self.parse_array_or_dict(line, col);
            }
            // [项目扩展] 字节串字面量 `b"..."` ⇒ **脱糖**成 `ARRAY[INTEGER]`。
            //
            // ⚠ 为什么脱糖而不是新增 AST 节点：语言里**没有 BYTES 类型**
            //   （`wlwl schema` 的类型表里没有）⇒ 字节的唯一表示就是
            //   `ARRAY[INTEGER]`（与 `std.fs::READ_BYTES` / `WRITE_BYTES` 同形）。
            //   脱糖 ⇒ **不新增类型、不新增 AST 节点、不动求值器**；
            //   代价是 `wlwl fmt` 会把 `b"Hi"` 打印成 `[72, 105]`（值等价）。
            TokenKind::BytesLit(bytes) => {
                let span = Span {
                    file: self.file.clone(),
                    line_start: line,
                    col_start: col,
                    line_end: t.span.2,
                    col_end: t.span.3,
                };
                let items = bytes
                    .into_iter()
                    .map(|b| Expr::Literal(Literal::Integer(i64::from(b)), span.clone()))
                    .collect();
                return Ok(Expr::Array { items, span });
            }
            // v0.6 §1.8: interpolated string. Bracketed by
            // `StrStart ... StrEnd`; segments are either `StrText`
            // or a recursively-parsed expression.
            TokenKind::StrStart => {
                return self.parse_interpolated_string(line, col);
            }
            other => {
                return Err(self.err_at(
                    EC::E0010,
                    format!("expected literal, got {:?}", other),
                    t.span,
                ));
            }
        };
        let mut base = Expr::Literal(
            lit,
            Span {
                file: self.file.clone(),
                line_start: line,
                col_start: col,
                line_end: t.span.2,
                col_end: t.span.3,
            },
        );
        // v0.8.1 D8-012: spec §A.2 grammar `PostfixExpr = Primary { Postfix }`,
        // `Primary` 含 `Literal` — 任何 Literal 形式进入 PostfixExpr 都是合法
        // 文法。spec §4.5 prose 字面只列 "数组/字典字面量之后",但 §4.5 同节
        // 还说 "INDEX_GET 字符串接受整数索引,按码点返回单字符字符串,越界 E0036"
        // — 语义端已经接受字符串 receiver,且 grammar 字面允许 postfix。
        // 仅 StringLit 走 apply_postfix_loop(其它字面量 postfix 无语义):
        //   "hi"[0]            → INDEX_GET("hi", 0)
        //   "hi"[1]            → INDEX_GET("hi", 1)
        //   "hi"[0] = "x"      → INDEX_SET("hi", 0, "x")(eval 端会拒,spec §4.5)
        // 整数字面量 / 浮点字面量 / Boolean / Null 不允许 postfix:
        //   3[0]               → parser 仍报 E0010 (现有路径 unchanged)
        //   TRUE[0]            → 同上
        if is_string_lit {
            base = self.apply_postfix_loop(base, line, col)?;
        }
        Ok(base)
    }

    /// Parse the segments of an interpolated string literal
    /// (v0.6 §1.8). Called after the leading `StrStart` token has
    /// been consumed. Terminates on `StrEnd`.
    ///
    /// Always produces `Literal::Interpolated(Vec<StrPart>)` (even
    /// when the body is just text) so the AST shape is uniform. The
    /// single-text degenerate case is preserved as-is — the
    /// interpreter decides whether to render via `STR` per segment.
    fn parse_interpolated_string(&mut self, line: u32, col: u32) -> WlwlResult<Expr> {
        let mut parts: Vec<StrPart> = Vec::new();
        loop {
            match self.peek().clone() {
                TokenKind::StrText(s) => {
                    let tok = self.advance();
                    parts.push(StrPart::Text(s));
                    let _ = tok; // span captured separately below
                }
                TokenKind::StrEnd => {
                    let end_tok = self.advance();
                    return Ok(Expr::Literal(
                        Literal::Interpolated(parts),
                        Span {
                            file: self.file.clone(),
                            line_start: line,
                            col_start: col,
                            line_end: end_tok.span.2,
                            col_end: end_tok.span.3,
                        },
                    ));
                }
                // Anything else inside the interpolation body is the
                // start of an expression; parse a full expression and
                // wrap it in `StrPart::Expr`.
                _ => {
                    let expr = self.parse_expr()?;
                    parts.push(StrPart::Expr(Box::new(expr)));
                }
            }
        }
    }

    /// Parse an array or dict literal.
    ///
    /// spec v0.3 §4.5 says a literal must not mix bare values and
    /// `k: v` pairs, and the violation is **W0020** (a warning,
    /// not an error).  P3-013 makes the parser tolerate the mix
    /// by promoting to a dict (the more permissive container) and
    /// emitting W0020 once per mixed literal:
    ///
    /// - `[1, 2, 3]`          → Array { items: [...] }, no warning.
    /// - `["a": 1, "b": 2]`   → Dict  { entries: [...] }, no warning.
    /// - `[1, "a": 2]`        → promoted to Dict; previous items
    ///   become `(0, 1)`, `(1, ...)` integer-keyed entries; the new
    ///   entry becomes `(e, v)`.  W0020 emitted.
    /// - `["a": 1, 2]`        → promoted to Dict (already in dict
    ///   mode); the bare `2` becomes `(N, 2)` with synthetic integer
    ///   key where N is the current entry count.  W0020 emitted.
    ///
    /// The promotion is one-way: we always converge to a Dict
    /// because dicts can hold arbitrary key types whereas Arrays
    /// must be homogeneous by §4.4.  This is an explicit
    /// best-effort, not a formal recovery; the warning is the
    /// signal that the source should be split.
    fn parse_array_or_dict(&mut self, line: u32, col: u32) -> WlwlResult<Expr> {
        if matches!(self.peek(), TokenKind::RBracket) {
            self.advance(); // ']'
            return Ok(Expr::Array {
                items: vec![],
                span: Span {
                    file: self.file.clone(),
                    line_start: line,
                    col_start: col,
                    line_end: line,
                    col_end: col,
                },
            });
        }
        let first = self.parse_expr()?;
        let mut entries: Vec<(Expr, Expr)> = Vec::new();
        let mut items: Vec<Expr> = Vec::new();
        let mut is_dict = matches!(self.peek(), TokenKind::Colon);

        if is_dict {
            self.advance(); // ':'
            let v = self.parse_expr()?;
            entries.push((first, v));
        } else {
            items.push(first);
        }

        let mut emitted_w0020 = false;

        while matches!(self.peek(), TokenKind::Comma) {
            let comma = self.advance();
            // [SR-025] 附录 A.2 的 `ArrayLit` / `DictLit` 不接受尾逗号。
            if matches!(self.peek(), TokenKind::RBracket) {
                let what = if is_dict {
                    "dictionary literal"
                } else {
                    "array literal"
                };
                return Err(self.err_trailing_comma(what, comma.span));
            }
            let e = self.parse_expr()?;
            // The current span after the most-recent parse_expr is
            // the canonical "where the warning lives" location;
            // we re-read it on each branch so each branch has it in
            // scope without having to thread a separate binding
            // through the whole loop.
            let (line_e, col_e, _, _) = self.span_here();
            if is_dict {
                if matches!(self.peek(), TokenKind::Colon) {
                    self.advance();
                    let v = self.parse_expr()?;
                    entries.push((e, v));
                } else {
                    // Bare value inside a dict literal -- promote.
                    // Synthetic key = current entry count.
                    let key_span = Span {
                        file: self.file.clone(),
                        line_start: line_e,
                        col_start: col_e,
                        line_end: line_e,
                        col_end: col_e,
                    };
                    let key = Expr::Literal(Literal::Integer(entries.len() as i64), key_span);
                    entries.push((key, e));
                    self.warnings.push(Warning::new(
                        EC::W0020,
                        "dict literal contains a bare value (mixed with kv pairs); promoted to synthetic-key entry",
                        (line, col, line_e, col_e),
                    ));
                    emitted_w0020 = true;
                }
            } else {
                if matches!(self.peek(), TokenKind::Colon) {
                    // Array promoted to dict: rewrite collected
                    // items as `(i, item)` integer-keyed entries
                    // and continue in dict mode.
                    for (i, item) in items.into_iter().enumerate() {
                        let key_span = Span {
                            file: self.file.clone(),
                            line_start: line_e,
                            col_start: col_e,
                            line_end: line_e,
                            col_end: col_e,
                        };
                        let key = Expr::Literal(Literal::Integer(i as i64), key_span);
                        entries.push((key, item));
                    }
                    items = Vec::with_capacity(0);
                    is_dict = true;
                    self.advance(); // ':'
                    let v = self.parse_expr()?;
                    entries.push((e, v));
                    self.warnings.push(Warning::new(
                        EC::W0020,
                        "array literal contains a kv pair; promoted all entries to dict with integer keys",
                        (line, col, line_e, col_e),
                    ));
                    emitted_w0020 = true;
                } else {
                    items.push(e);
                }
            }
        }
        self.expect_specific(EC::E0011, "']'")?;
        let (_, _, line_end, col_end) = self.span_here();
        // The synthetic key-spans for the promote-from-array
        // path use the *closing* `]` location as a stand-in. We
        // emit W0020 above with the literal opening `]` (col)
        // for the warning span; the result Expr span covers
        // the whole literal.
        let _ = emitted_w0020;
        // v0.8 §2.4 / D8-004: array / dict literals may now carry
        // postfix chains (`[1,2,3][0]`, `["a":1]["a"][0]`, etc.).
        // Build the literal into `base`, then route through the same
        // postfix loop that `parse_call_or_ident` uses.
        let mut base: Expr = if is_dict {
            Expr::Dict {
                entries,
                span: Span {
                    file: self.file.clone(),
                    line_start: line,
                    col_start: col,
                    line_end,
                    col_end,
                },
            }
        } else {
            Expr::Array {
                items,
                span: Span {
                    file: self.file.clone(),
                    line_start: line,
                    col_start: col,
                    line_end,
                    col_end,
                },
            }
        };
        // v0.8 §2.4 / D8-004: literal subscripts allowed.
        base = self.apply_postfix_loop(base, line, col)?;
        Ok(base)
    }

    fn parse_paren_block(&mut self) -> WlwlResult<Expr> {
        let (line, col, _, _) = self.span_here();
        self.advance(); // '('
        let block = self.parse_block(true)?;
        self.expect_specific(EC::E0011, "')'")?;
        let (_, _, line_end, col_end) = self.span_here();
        let new_span = Span {
            file: self.file.clone(),
            line_start: line,
            col_start: col,
            line_end,
            col_end,
        };
        let base = match block {
            Expr::Block { exprs, .. } => Expr::Block {
                exprs,
                span: new_span,
            },
            other => other,
        };
        // ⚠【R2-007】括号序列**也是**后缀链的合法挂载点。
        //
        // 判据(规范原文):附录 A 的产生式 `PostfixExpr = Primary { Postfix }`
        // 里的 `Primary` **含** `"(" Block ")"` ⇒ `(d)["a"]` / `(d).a` 是
        // **一致程序**;而 §0.4「一个实现是一致的,当且仅当它接受**所有**
        // 一致的程序**并产生本规范规定的结果」⇒ 实现**必须**接受它。
        //
        // 缺陷形态:后缀链只挂在「标识符头」与「数组/字典字面量头」上
        // ⇒ 括号序列头**不被接受** ⇒ `(d).a` 报 `E0011: expected ')', got Dot`。
        //
        // ⚠ §4.5 的挂载点枚举原先**没列**括号序列 —— 那一处已同步补上
        //   (`docs/wlwl-spec-reference.md` §4.5),否则两处条文继续互相矛盾。
        // ⚠ 块**本身**的语义不变:后缀链只作用在块求值出来的**值**上。
        self.apply_postfix_loop(base, line, col)
    } // ── Type expression parser (P3-010) ─────────────────────────────
      //
      // parse_type_annotation collects the type annotation's tokens
      // as a flat Vec<String>, then hands it to this entry point
      // which builds a structured TypeExpr (Ident / Array / Generic).
    fn parse_type_expr_from_pieces(
        &self,
        pieces: &[String],
        sl: u32,
        sc: u32,
    ) -> WlwlResult<TypeExpr> {
        let mut p = TypeExprParser {
            pieces,
            pos: 0,
            file: self.file.clone(),
        };
        let expr = p.parse_expr(sl, sc)?;
        if p.pos < p.pieces.len() {
            let rest: Vec<String> = p.pieces[p.pos..].to_vec();
            // v0.10 Step 9:`:` 只可能来自「裸标识符 + 约束」,而那条路已经
            // 由 `parse_expr` 处理完了。所以**剩下的** pieces 里出现 `:`,
            // 一定是写错了位置(给容器加约束之类)。这里报错,而不是沿用
            // 下面那个「兜底拼成 `Named`」的静默吸收 —— 那正是 Step 3 记下
            // 的那个坑(箭头形式被吸收成 `Named("( INTEGER ) - > STRING")`)。
            if rest.iter().any(|t| t == ":") {
                return Err(WlwlDiagnostic::new(
                    EC::E0010,
                    E0010_CONSTRAINT_ON_COMPOSITE.to_string(),
                    Location::point(&self.file, sl, sc),
                )
                .into());
            }
            return Ok(TypeExpr::Generic {
                // [v0.10.1 / R10-020] 保留**整条**标注的原文,而不是只留
                // 剩余 token。
                //
                // 旧写法 `rest.join(" ")` 把 `parse_expr` 已经消费掉的头扔了:
                // `DICT<STRING>` 先解析出 `Ident{name:"DICT"}`,剩下
                // `< STRING >`,于是 name 变成 `"< STRING >"` —— 头没了。
                // formatter 写回去时输出 `< STRING >`,而 `<` 开头的类型根本
                // 不是合法类型表达式,再 parse 直接 E0010。也就是说
                // 「fmt 产出不可重解析源码」这条路的**源头在解析器**,
                // 渲染层再怎么改都补不回来一个已经被丢掉的 `DICT`。
                //
                // 带上头之后,`DICT<STRING>` → name `"DICT < STRING >"` →
                // fmt 写回 `DICT < STRING >` → 再 parse 又回到同一个 name,
                // 往返闭合且 fmt 幂等。解析的**判定**没有任何变化(仍然是
                // 静默吸收),改变的只是被保留下来的文本。
                name: pieces.join(" "),
                args: vec![],
                span: Span {
                    file: self.file.clone(),
                    line_start: sl,
                    col_start: sc,
                    line_end: sl,
                    col_end: sc,
                },
            });
        }
        Ok(expr)
    }
}

// ── TypeExprParser (free helper) ────────────────────────────

/// 规范 §2.6 事实 ③ / 附录 A 注 ③ 的诊断文案(逐字起头):
/// 「显式约束只跟在**裸标识符**后」⇒ 给**容器**加约束报 `E0010`。
///
/// ⚠ 顶层那条检查(平铺 pieces 里还剩 `:`)与类型实参层那条检查
/// (`parse_braced` 里实参后面还剩 `:`)**必须**共用同一句文案 ——
/// 同一个缺陷形态只该有一条诊断,文案分叉会让按字符串匹配的下游工具
/// 漏掉其中一条。
const E0010_CONSTRAINT_ON_COMPOSITE: &str =
    "a type constraint may only follow a bare type variable \
     (e.g. `T: Comparable`), not a type like ARRAY[…] or DICT[…]";

struct TypeExprParser<'a> {
    pieces: &'a [String],
    pos: usize,
    file: String,
}

impl<'a> TypeExprParser<'a> {
    fn parse_expr(&mut self, sl: u32, sc: u32) -> WlwlResult<TypeExpr> {
        let head = self.peek().to_string();
        if head == "ARRAY" {
            self.pos += 1;
            return self.parse_braced("ARRAY", sl, sc);
        }
        if !is_ident(&head) {
            return Err(WlwlDiagnostic::new(
                EC::E0010,
                format!("expected type expression, got `{}`", head),
                Location::point(&self.file, sl, sc),
            )
            .into());
        }
        self.pos += 1;
        if self.peek() == "[" {
            return self.parse_braced(&head, sl, sc);
        }
        // v0.10 Step 9(计划书 §5.2 / D-5):裸标识符后可以跟一个显式约束
        // —— `T: Comparable`。**这一处同时覆盖两个入口**:
        // `parse_braced` 用它解析方括号里的类型参数(`ARRAY[T: Comparable]`),
        // `parse_type_expr_from_pieces` 用它解析整条平铺注解
        // (`(x: T: Comparable)`),两者都汇到 `parse_expr`。
        if self.peek() == ":" {
            self.pos += 1;
            let bound = self.parse_expr(sl, sc)?;
            // [v0.10.1 / R10-025] 约束**只允许一层**。
            //
            // 规范文法(附录 A)`BoundedVar = identifier ":" Type`,`Type`
            // 本身不含 `:`。旧实现递归调用 `parse_expr` 解析 bound,于是
            // `T: A: B` 里的第二个 `:` 又被内层当成又一个 `Bounded`,
            // 一路递归**静默通过** —— 造出一个约束套约束的伪类型。实测
            // `T: Comparable: Integer` rc=0,静态层一条诊断都不发。
            //
            // 判据查的是**结果**而不是「后面还有没有 `:`」:内层递归会把那个
            // `:` 一起吃掉,查 token 永远查不到。`Bounded` 的 bound 又是
            // `Bounded`,就是嵌套,如实报告。
            if matches!(bound, TypeExpr::Bounded { .. }) {
                return Err(WlwlDiagnostic::new(
                    EC::E0010,
                    "a type constraint may not be nested \
                     (`T: Comparable: Integer` is not a type); \
                     the grammar allows at most one constraint per type variable"
                        .to_string(),
                    Location::point(&self.file, sl, sc),
                )
                .into());
            }
            return Ok(TypeExpr::Bounded {
                name: head,
                bound: Box::new(bound),
                span: self.span_here(sl, sc),
            });
        }
        Ok(TypeExpr::Ident {
            name: head,
            span: self.span_here(sl, sc),
        })
    }

    fn parse_braced(&mut self, head: &str, sl: u32, sc: u32) -> WlwlResult<TypeExpr> {
        if self.peek() != "[" {
            return Err(WlwlDiagnostic::new(
                EC::E0010,
                format!("expected `[` after `{}` in type expression", head),
                Location::point(&self.file, sl, sc),
            )
            .into());
        }
        self.pos += 1;
        let mut args = Vec::new();
        loop {
            // 类型参数的约束由 `parse_expr` 识别(它在裸标识符后吃 `:`),
            // 所以这里**不用**再单独处理 `:` —— 一个参数后面跟着 `:` 却
            // 不是「裸标识符 + 约束」时,自然落到下面的 `other` 分支报
            // E0012(而不是被静默吸收成 `Named`)。
            args.push(self.parse_expr(sl, sc)?);
            match self.peek() {
                "," => {
                    self.pos += 1;
                }
                "]" => {
                    self.pos += 1;
                    break;
                }
                // ⚠ **[v0.11.3 / R2-009]** 刚解析完的类型实参后面跟着 `:`。
                //
                // 判据是「谁被约束」:约束只允许跟在**裸标识符**后(规范 §2.6
                // 事实 ③ / 附录 A 注 ③)。`parse_expr` 只有在头是**裸标识符**
                // 时才会自己吃下 `:`(于是产出 `Bounded`);头是容器
                // (`ARRAY[…]` / `DICT[…,…]`)时它**不吃**,`:` 就留在这里 ——
                // 所以「这里还剩一个 `:`」等价于「刚解析的那个类型是容器」。
                //
                // ⚠ 修之前这条只报 E0012(「expected `,` or `]`」)—— 语法错
                // 是对的,但**码与文案都不是规范说的那条**:规范 §2.6 明写
                // 「给容器加约束报 `E0010: a type constraint may only follow a
                // bare type variable`」。同一个缺陷形态,顶层那条
                // (`ARRAY[INTEGER] : Comparable`)报 E0010、括号里这条报 E0012 ——
                // 诊断码分叉,下游按码分流会漏掉一半。
                ":" => {
                    return Err(WlwlDiagnostic::new(
                        EC::E0010,
                        E0010_CONSTRAINT_ON_COMPOSITE.to_string(),
                        Location::point(&self.file, sl, sc),
                    )
                    .into());
                }
                other => {
                    return Err(WlwlDiagnostic::new(
                        EC::E0012,
                        format!("expected `,` or `]` in type expression, got `{}`", other),
                        Location::point(&self.file, sl, sc),
                    )
                    .into());
                }
            }
        }
        let span = self.span_here(sl, sc);
        if head == "ARRAY" && args.len() == 1 {
            Ok(TypeExpr::Array {
                element: Box::new(args.into_iter().next().unwrap()),
                span,
            })
        } else {
            Ok(TypeExpr::Generic {
                name: head.to_string(),
                args,
                span,
            })
        }
    }

    fn peek(&self) -> &str {
        if self.pos < self.pieces.len() {
            self.pieces[self.pos].as_str()
        } else {
            ""
        }
    }

    fn span_here(&self, sl: u32, sc: u32) -> Span {
        Span {
            file: self.file.clone(),
            line_start: sl,
            col_start: sc,
            line_end: sl,
            col_end: sc,
        }
    }
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        // [v0.10.1 / R10-026] 与 **lexer** 的标识符判定对齐。
        //
        // lexer 侧 P3-011 §3.1 早就明确支持非 ASCII 字母(中文标识符),
        // `c >= 0xC0` 那条分支专门把多字节码点送进同一个标识符读取器。
        // 但类型层这个 `is_ident` 只认 ASCII,于是 `LET(x: 整数, 1)` 报
        // `E0010: expected type expression, got '整数'` —— **同一个 token,
        // 值表达式的位置认得,类型注解的位置不认**。
        //
        // 用 Unicode 属性而不是 `is_ascii_*`:汉字是 alphabetic;首字符与
        // 后续字符的规则保持不变(首字符不能是数字)。
        Some(c) if c.is_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_integer_literal() {
        let e = parse("42", "t.wll").unwrap();
        assert!(matches!(e, Expr::Literal(Literal::Integer(42), _)));
    }

    #[test]
    fn parse_let() {
        let e = parse("LET(x, 1);", "t.wll").unwrap();
        match e {
            Expr::Let { name, value, .. } => {
                assert_eq!(name, "x");
                assert!(matches!(*value, Expr::Literal(Literal::Integer(1), _)));
            }
            _ => panic!("expected LET"),
        }
    }

    #[test]
    fn parse_if_then_else() {
        let e = parse(r#"IF(==(x, 0), "zero", "non-zero");"#, "t.wll").unwrap();
        match e {
            Expr::If { else_branch, .. } => assert!(else_branch.is_some()),
            _ => panic!("expected IF"),
        }
    }

    #[test]
    fn parse_if_no_else() {
        let e = parse("IF(==(x, 0), PRINT(0));", "t.wll").unwrap();
        match e {
            Expr::If { else_branch, .. } => assert!(else_branch.is_none()),
            _ => panic!("expected IF"),
        }
    }

    #[test]
    fn parse_while() {
        let e = parse("WHILE(<(x, 10), LET(x, +(x, 1)));", "t.wll").unwrap();
        assert!(matches!(e, Expr::While { .. }));
    }

    #[test]
    fn parse_for() {
        let e = parse("FOR(i, [1, 2, 3], PRINT(i));", "t.wll").unwrap();
        match e {
            Expr::For { var, .. } => assert_eq!(var, "i"),
            _ => panic!("expected FOR"),
        }
    }

    #[test]
    fn parse_fun_zero_params() {
        let e = parse("FUN((), 42);", "t.wll").unwrap();
        match e {
            Expr::Fun { params, .. } => assert_eq!(params.len(), 0),
            _ => panic!("expected FUN"),
        }
    }

    #[test]
    fn parse_fun_two_params() {
        let e = parse("FUN((a, b), +(a, b));", "t.wll").unwrap();
        match e {
            Expr::Fun { params, .. } => assert_eq!(
                params.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
                vec!["a".to_string(), "b".to_string()]
            ),
            _ => panic!("expected FUN"),
        }
    }

    #[test]
    fn parse_return_with_value() {
        let e = parse("RETURN(42);", "t.wll").unwrap();
        match e {
            Expr::Return { value, .. } => assert!(value.is_some()),
            _ => panic!("expected RETURN"),
        }
    }

    #[test]
    fn parse_return_void() {
        let e = parse("RETURN();", "t.wll").unwrap();
        match e {
            Expr::Return { value, .. } => assert!(value.is_none()),
            _ => panic!("expected RETURN"),
        }
    }

    #[test]
    fn parse_break_continue() {
        assert!(matches!(
            parse("BREAK();", "t.wll").unwrap(),
            Expr::Break { .. }
        ));
        assert!(matches!(
            parse("CONTINUE();", "t.wll").unwrap(),
            Expr::Continue { .. }
        ));
    }

    #[test]
    fn parse_ok_err_panic() {
        assert!(matches!(parse("OK(1);", "t.wll").unwrap(), Expr::Ok { .. }));
        assert!(matches!(
            parse("ERR(\"bad\");", "t.wll").unwrap(),
            Expr::Err { .. }
        ));
        assert!(matches!(
            parse("PANIC(\"oops\");", "t.wll").unwrap(),
            Expr::Panic { .. }
        ));
    }

    #[test]
    fn parse_try_isok_iserr_ordie() {
        assert!(matches!(
            parse("TRY(OK(1));", "t.wll").unwrap(),
            Expr::Try { .. }
        ));
        // [v0.12.0 / R-4] `IS_OK` / `IS_ERR` / `OR_DIE` **不再是关键字** ⇒
        // 它们走**通用调用路径**(`Expr::Call`),由求值器按名字解析。
        // ⇒ AST 形状从「特殊形态」变成「普通调用」,**语义面不变**。
        for (src, name) in [
            ("IS_OK(OK(1));", "IS_OK"),
            ("IS_ERR(ERR(1));", "IS_ERR"),
            ("OR_DIE(ERR(1), 0);", "OR_DIE"),
        ] {
            let e = parse(src, "t.wll").unwrap();
            match e {
                Expr::Call { name: n, args, .. } => {
                    assert_eq!(n, name, "{src} must parse as a call to {name}");
                    assert!(!args.is_empty(), "{src} must carry its arguments");
                }
                other => panic!("expected a call to {name}, got {other:?}"),
            }
        }
    }

    #[test]
    fn parse_is_ok_family_are_usable_as_plain_identifiers() {
        // [v0.12.0 / R-4] 它们**不是**关键字 ⇒ 可以作绑定名 / 形参名
        // (遮蔽内建名的处置由**运行期**按 §3.5 决定,不是解析期拒绝)。
        for src in [
            "LET(IS_OK, 1);",
            "LET(IS_ERR, 1);",
            "LET(OR_DIE, 1);",
            "FUN((IS_OK), 1);",
        ] {
            assert!(
                parse(src, "t.wll").is_ok(),
                "{src} must parse — these names are not keywords"
            );
        }
    }

    #[test]
    fn parse_import_simple() {
        let e = parse(r#"IMPORT("math", ["add", "PI"]);"#, "t.wll").unwrap();
        match e {
            Expr::Import { path, names, .. } => {
                assert_eq!(path, "math");
                assert_eq!(names.len(), 2);
                assert_eq!(names[0].name, "add");
                assert_eq!(names[0].alias, None);
            }
            _ => panic!("expected IMPORT"),
        }
    }

    #[test]
    fn parse_import_with_rename() {
        let e = parse(
            r#"IMPORT("math", ["add": "math_add", "PI": "MATH_PI"]);"#,
            "t.wll",
        )
        .unwrap();
        match e {
            Expr::Import { names, .. } => {
                assert_eq!(names[0].name, "add");
                assert_eq!(names[0].alias.as_deref(), Some("math_add"));
                assert_eq!(names[1].name, "PI");
                assert_eq!(names[1].alias.as_deref(), Some("MATH_PI"));
            }
            _ => panic!("expected IMPORT"),
        }
    }

    #[test]
    fn parse_export() {
        let e = parse(r#"EXPORT(["add", "PI"]);"#, "t.wll").unwrap();
        match e {
            Expr::Export { names, .. } => {
                assert_eq!(names.len(), 2);
                assert_eq!(names[1].name, "PI");
            }
            _ => panic!("expected EXPORT"),
        }
    }

    // ---- v0.10 Step 8: default 臂省略与否的记号 ----

    /// spec §7.6:default 可省略,省略时 parser 补一个 `NULL` 字面量。
    /// 静态层要能分辨「作者写了」与「我们补的」—— 所以 AST 上带
    /// `default_synthetic` 记号(求值语义两边一致)。
    #[test]
    fn an_omitted_default_arm_is_marked_synthetic() {
        let e = parse("MATCH(1, [[1, 1]]);", "t.wll").expect("parses");
        match e {
            Expr::Match {
                default_synthetic,
                default,
                ..
            } => {
                assert!(default_synthetic, "omitted default must be marked");
                // 补出来的是 NULL 字面量,求值侧照旧吃它。
                assert!(matches!(*default, Expr::Literal(Literal::Null, _)));
            }
            other => panic!("expected MATCH, got {:?}", other),
        }
    }

    // ---- v0.10 Step 9 (P1-2 / D-5): `T: Comparable` 显式约束 ----

    /// D-5 的「最小显式约束」:一个类型变量**就是**「裸标识符 + 约束」。
    /// 顶层注解与方括号内的类型参数两条路径都要能写。
    #[test]
    fn an_explicit_constraint_parses_in_both_positions() {
        // 顶层(形参 / 返回注解走的平铺 pieces 路径)
        let e = parse(
            "LET(f, FUN((x: T: Comparable) : T: Comparable, x));",
            "t.wll",
        )
        .expect("parses");
        let Expr::Let { value, .. } = e else {
            panic!("expected LET");
        };
        let Expr::Fun {
            params,
            return_type,
            ..
        } = value.as_ref()
        else {
            panic!("expected FUN");
        };
        let bound = params[0].type_annotation.as_ref().expect("annotated");
        match &bound.expr {
            TypeExpr::Bounded { name, bound: b, .. } => {
                assert_eq!(name, "T");
                assert!(matches!(b.as_ref(), TypeExpr::Ident { name, .. } if name == "Comparable"));
            }
            other => panic!("expected Bounded, got {:?}", other),
        }
        let ret = return_type.as_ref().expect("annotated").expr.clone();
        assert!(
            matches!(&ret, TypeExpr::Bounded { name, .. } if name == "T"),
            "return annotation must carry the same variable: {:?}",
            ret
        );

        // 方括号内(类型参数)
        let e = parse("LET(xs: ARRAY[T: Comparable], [1]);", "t.wll").expect("parses");
        let Expr::Let {
            type_annotation: Some(a),
            ..
        } = e
        else {
            panic!("expected LET with annotation");
        };
        match &a.expr {
            TypeExpr::Array { element, .. } => assert!(
                matches!(element.as_ref(), TypeExpr::Bounded { name, .. } if name == "T"),
                "{:?}",
                element
            ),
            other => panic!("expected ARRAY, got {:?}", other),
        }
    }

    /// 约束**只**跟在裸标识符上。给容器加约束是无意义的,而且静默吸收成
    /// `Named` 正是 Step 3 记下的那个坑 —— 所以这里必须报错。
    #[test]
    fn a_constraint_may_not_follow_a_composite_type() {
        for src in [
            "LET(xs: ARRAY[INTEGER]: Comparable, [1]);",
            "LET(d: DICT[STRING, INTEGER]: Comparable, [1]);",
        ] {
            let err = parse(src, "t.wll").expect_err(src);
            assert!(
                err.diagnostic().message.contains("type constraint"),
                "{}",
                err.diagnostic().message
            );
        }
    }

    /// 没有约束的裸名字**仍然是普通标识符** —— 它是不透明类型
    /// (`Named`),不是类型变量。那条拼错类型名的诊断(E0110)因此原样保留,
    /// 泛型语法没有削弱它。
    #[test]
    fn a_bare_unknown_name_is_still_an_opaque_type() {
        let e = parse("LET(x: Foo, 1);", "t.wll").expect("parses");
        let Expr::Let {
            type_annotation: Some(a),
            ..
        } = e
        else {
            panic!("expected LET with annotation");
        };
        assert!(matches!(&a.expr, TypeExpr::Ident { name, .. } if name == "Foo"));
    }

    #[test]
    fn an_explicit_default_arm_is_not_marked_synthetic() {
        for src in ["MATCH(1, [[1, 1]], 0);", "MATCH(1, [[1, 1]], NULL);"] {
            let e = parse(src, "t.wll").expect("parses");
            match e {
                Expr::Match {
                    default_synthetic, ..
                } => assert!(!default_synthetic, "explicit default: {src}"),
                other => panic!("expected MATCH, got {:?}", other),
            }
        }
    }

    // ---- v0.10 Step 6 (C2 / D-3): SEALED([...]) 前缀调用声明 ----

    #[test]
    fn parse_sealed_takes_the_same_name_list_grammar_as_export() {
        let e = parse(r#"SEALED(["add", "PI"]);"#, "t.wll").unwrap();
        match e {
            Expr::Sealed { names, span, .. } => {
                assert_eq!(names.len(), 2);
                assert_eq!(names[0].name, "add");
                assert_eq!(names[1].name, "PI");
                assert_eq!(span.line_start, 1);
            }
            other => panic!("expected SEALED, got {:?}", other),
        }
    }

    #[test]
    fn parse_sealed_accepts_bare_identifiers_and_renames() {
        // 与 EXPORT/IMPORT 共用 `parse_import_name_list`,两种写法都要过。
        let e = parse(r#"SEALED([add, "mul": "times"]);"#, "t.wll").unwrap();
        match e {
            Expr::Sealed { names, .. } => {
                assert_eq!(names[0].name, "add");
                assert_eq!(names[0].alias, None);
                assert_eq!(names[1].name, "mul");
                assert_eq!(names[1].alias.as_deref(), Some("times"));
            }
            other => panic!("expected SEALED, got {:?}", other),
        }
    }

    /// D-3 的核心承诺:词法面零扩张。`SEALED` 不是关键字,所以**不带括号**
    /// 的裸用法仍然是普通标识符引用,不会被这条声明语法吃掉。
    #[test]
    fn bare_sealed_without_parens_is_still_a_variable_reference() {
        let e = parse("PRINT(SEALED);", "t.wll").unwrap();
        match &e {
            Expr::Call { name, args, .. } => {
                assert_eq!(name, "PRINT");
                assert!(matches!(args[0], Expr::Var(ref n, _) if n == "SEALED"));
            }
            other => panic!("expected a call, got {:?}", other),
        }
    }

    /// [REVIEW P0-3] `SEALED` 的判别契约:P0-3 之后**没有任何**形态会让
    /// parser 硬失败。
    ///
    /// 理由是兼容优先:既然 `SEALED` 是标识符而非关键字,v0.9 就允许用户
    /// 自定义同名函数,那么「长得像声明但不是合法声明」的源码在 v0.9 里
    /// 本来就是一次普通调用。把它判成解析错 = 破坏「任何 v0.9 程序默认可
    /// 观察行为不变」。所以契约改成:**要么是合法声明,要么退回普通调用。**
    ///
    /// 代价要说清楚:写错声明(`SEALED([1])`)不再得到「名字列表必须是
    /// 字符串」这种就地的语法错,而是变成一次对 `SEALED` 的调用,到运行
    /// 期报「未定义的名字」。这是有意接受的降级。
    #[test]
    fn sealed_always_resolves_to_a_declaration_or_an_ordinary_call() {
        // 合法声明。
        assert!(matches!(
            parse(r#"SEALED(["add"]);"#, "t.wll").unwrap(),
            Expr::Sealed { .. }
        ));
        // 这些都不是合法声明,必须全部退回普通调用而不是报错。
        for src in [
            "SEALED();",
            r#"SEALED("add");"#,
            "SEALED(41);",
            "SEALED([1]);",
            "SEALED([1, 2, 3]);",
        ] {
            let e = parse(src, "t.wll").unwrap_or_else(|e| panic!("{src} must parse, got: {e}"));
            assert!(
                !matches!(e, Expr::Sealed { .. }),
                "{src} must NOT be a declaration"
            );
        }
    }

    #[test]
    fn parse_import_accepts_wlwl_namespace_path() {
        // Phase 4 batch 1: `wlwl:std.X` namespace prefix is accepted
        // at parse time. The module loader resolves it to a std
        // module; if the name is unknown the loader surfaces E0040.
        let e = parse(r#"IMPORT("wlwl:std.io", ["PRINT"]);"#, "t.wll").unwrap();
        match e {
            Expr::Import { path, names, .. } => {
                assert_eq!(path, "wlwl:std.io");
                assert_eq!(names.len(), 1);
                assert_eq!(names[0].local_name(), "PRINT");
            }
            _ => panic!("expected IMPORT"),
        }
    }

    #[test]
    fn parse_import_accepts_third_party_namespace() {
        // Phase 4 batch 2: the parser accepts any non-empty path,
        // including `<ns>:<name>` third-party references. The
        // ModuleLoader resolves them against the project manifest;
        // an unregistered namespace is E0043 at eval time, not
        // parse time.
        let e = parse(r#"IMPORT("myteam:utils", ["x"]);"#, "t.wll").unwrap();
        match e {
            Expr::Import { path, names, .. } => {
                assert_eq!(path, "myteam:utils");
                assert_eq!(names[0].local_name(), "x");
            }
            _ => panic!("expected IMPORT"),
        }

        let e = parse(r#"IMPORT("./other", ["x"]);"#, "t.wll").unwrap();
        match e {
            Expr::Import { path, .. } => assert_eq!(path, "./other"),
            _ => panic!("expected IMPORT"),
        }
    }

    #[test]
    fn parse_import_rejects_empty_path() {
        // Only surface-level error left: an empty IMPORT path.
        let err = parse(r#"IMPORT("", ["x"]);"#, "t.wll").unwrap_err();
        assert_eq!(err.diagnostic().code, EC::E0043);
    }

    #[test]
    fn parse_call_no_args() {
        let e = parse("PRINT();", "t.wll").unwrap();
        match e {
            Expr::Call { name, args, .. } => {
                assert_eq!(name, "PRINT");
                assert_eq!(args.len(), 0);
            }
            _ => panic!("expected call"),
        }
    }

    #[test]
    fn parse_call_with_args() {
        let e = parse("PRINT(\"hi\");", "t.wll").unwrap();
        match e {
            Expr::Call { name, args, .. } => {
                assert_eq!(name, "PRINT");
                assert_eq!(args.len(), 1);
            }
            _ => panic!("expected call"),
        }
    }

    #[test]
    fn parse_call_with_operator_name() {
        // + / == etc. become Call nodes with the operator spelling as the name.
        let e = parse("+(1, 2);", "t.wll").unwrap();
        match e {
            Expr::Call { name, args, .. } => {
                assert_eq!(name, "+");
                assert_eq!(args.len(), 2);
            }
            _ => panic!("expected call with op name"),
        }
        let e = parse("==(x, 0);", "t.wll").unwrap();
        match e {
            Expr::Call { name, .. } => assert_eq!(name, "=="),
            _ => panic!("expected == call"),
        }
    }

    #[test]
    fn parse_array() {
        let e = parse("[1, 2, 3];", "t.wll").unwrap();
        match e {
            Expr::Array { items, .. } => assert_eq!(items.len(), 3),
            _ => panic!("expected array"),
        }
    }

    #[test]
    fn parse_dict() {
        let e = parse("[\"a\": 1, \"b\": 2];", "t.wll").unwrap();
        match e {
            Expr::Dict { entries, .. } => assert_eq!(entries.len(), 2),
            _ => panic!("expected dict"),
        }
    }

    #[test]
    fn parse_missing_semicolon() {
        let err = parse("LET(x, 1) LET(y, 2);", "t.wll").unwrap_err();
        let d = err.diagnostic();
        assert_eq!(d.code, EC::E0013);
    }

    // -- Phase 3: v0.3 Sec. 2.4 type annotations (parsed, not checked) --

    #[test]
    fn parse_let_with_type_annotation() {
        let e = parse("LET(x: INTEGER, 1);", "t.wll").unwrap();
        match e {
            Expr::Let {
                name,
                type_annotation,
                ..
            } => {
                assert_eq!(name, "x");
                let ann = type_annotation.expect("expected annotation");
                assert_eq!(ann.text, "INTEGER");
            }
            _ => panic!("expected LET"),
        }
    }

    #[test]
    fn parse_let_without_type_annotation() {
        let e = parse("LET(x, 1);", "t.wll").unwrap();
        match e {
            Expr::Let {
                name,
                type_annotation,
                ..
            } => {
                assert_eq!(name, "x");
                assert!(type_annotation.is_none());
            }
            _ => panic!("expected LET"),
        }
    }

    #[test]
    fn parse_let_with_complex_type_annotation() {
        let e = parse("LET(xs: ARRAY[INTEGER], [1, 2, 3]);", "t.wll").unwrap();
        match e {
            Expr::Let {
                type_annotation, ..
            } => {
                let ann = type_annotation.expect("expected annotation");
                assert_eq!(ann.text, "ARRAY [ INTEGER ]");
            }
            _ => panic!("expected LET"),
        }
    }

    #[test]
    fn parse_fun_with_return_type_annotation() {
        let e = parse("FUN((a, b): INTEGER, +(a, b));", "t.wll").unwrap();
        match e {
            Expr::Fun {
                params,
                return_type,
                ..
            } => {
                assert_eq!(
                    params.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
                    vec!["a".to_string(), "b".to_string()]
                );
                let ann = return_type.expect("expected return annotation");
                assert_eq!(ann.text, "INTEGER");
            }
            _ => panic!("expected FUN"),
        }
    }

    #[test]
    fn parse_fun_without_return_type_annotation() {
        let e = parse("FUN((a, b), +(a, b));", "t.wll").unwrap();
        match e {
            Expr::Fun {
                params,
                return_type,
                ..
            } => {
                assert_eq!(
                    params.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
                    vec!["a".to_string(), "b".to_string()]
                );
                assert!(return_type.is_none());
            }
            _ => panic!("expected FUN"),
        }
    }

    #[test]
    fn parse_let_missing_value_after_type() {
        // Type annotation without trailing comma -> E0012 (expected ",")
        let err = parse("LET(x: INTEGER,);", "t.wll").unwrap_err();
        assert_eq!(err.diagnostic().code, EC::E0010); // value missing
    }

    #[test]
    fn parse_missing_rparen() {
        let err = parse("LET(x, 1;", "t.wll").unwrap_err();
        let d = err.diagnostic();
        assert_eq!(d.code, EC::E0011);
    }

    #[test]
    fn parse_fun_with_per_param_type_annotation() {
        // P3-007: per-parameter `name: Type` annotations on FUN.
        // The annotation is parsed not checked; the AST stores
        // `params: Vec<FunParam>` with `type_annotation: Some(...)`.
        let e = parse("FUN((x: INTEGER, y: STRING), PRINT(x, y));", "t.wll").unwrap();
        match e {
            Expr::Fun { params, .. } => {
                assert_eq!(params.len(), 2);
                assert_eq!(params[0].name, "x");
                let ann0 = params[0]
                    .type_annotation
                    .as_ref()
                    .expect("x has annotation");
                // Structured: TypeExpr::Ident { name: "INTEGER", ... }
                match &ann0.expr {
                    wlwl_ast::TypeExpr::Ident { name, .. } => {
                        assert_eq!(name, "INTEGER");
                    }
                    _ => panic!("expected Ident, got {:?}", ann0.expr),
                }
                assert_eq!(params[1].name, "y");
                let ann1 = params[1]
                    .type_annotation
                    .as_ref()
                    .expect("y has annotation");
                match &ann1.expr {
                    wlwl_ast::TypeExpr::Ident { name, .. } => {
                        assert_eq!(name, "STRING");
                    }
                    _ => panic!("expected Ident, got {:?}", ann1.expr),
                }
            }
            _ => panic!("expected FUN"),
        }
    }

    #[test]
    fn parse_fun_per_param_array_type() {
        // P3-010: structured `ARRAY<T>` type expression. Parses to
        // `TypeExpr::Array { element: Box<TypeExpr> }` (not Generic).
        let e = parse("FUN((xs: ARRAY[INTEGER]), PRINT(xs));", "t.wll").unwrap();
        match e {
            Expr::Fun { params, .. } => {
                let ann = params[0]
                    .type_annotation
                    .as_ref()
                    .expect("xs has annotation");
                match &ann.expr {
                    wlwl_ast::TypeExpr::Array { element, .. } => match &**element {
                        wlwl_ast::TypeExpr::Ident { name, .. } => {
                            assert_eq!(name, "INTEGER");
                        }
                        _ => panic!("expected inner Ident"),
                    },
                    _ => panic!("expected Array, got {:?}", ann.expr),
                }
            }
            _ => panic!("expected FUN"),
        }
    }

    #[test]
    fn parse_fun_per_param_generic_dict_type() {
        // P3-010: `DICT<K, V>` is `TypeExpr::Generic { name: "DICT", args }`.
        let e = parse("FUN((m: DICT[STRING, INTEGER]), PRINT(m));", "t.wll").unwrap();
        match e {
            Expr::Fun { params, .. } => {
                let ann = params[0]
                    .type_annotation
                    .as_ref()
                    .expect("m has annotation");
                match &ann.expr {
                    wlwl_ast::TypeExpr::Generic { name, args, .. } => {
                        assert_eq!(name, "DICT");
                        assert_eq!(args.len(), 2);
                    }
                    _ => panic!("expected Generic, got {:?}", ann.expr),
                }
            }
            _ => panic!("expected FUN"),
        }
    }

    #[test]
    fn parse_fun_mixed_annotated_and_bare_params() {
        // P3-007: only some parameters carry annotations; the
        // others must be `FunParam { name, type_annotation: None, .. }`.
        let e = parse("FUN((a, b: INTEGER, c), PRINT(a, b, c));", "t.wll").unwrap();
        match e {
            Expr::Fun { params, .. } => {
                assert_eq!(params.len(), 3);
                assert_eq!(params[0].name, "a");
                assert!(params[0].type_annotation.is_none());
                assert_eq!(params[1].name, "b");
                assert!(params[1].type_annotation.is_some());
                assert_eq!(params[2].name, "c");
                assert!(params[2].type_annotation.is_none());
            }
            _ => panic!("expected FUN"),
        }
    }
    // ---- P3-009f: TokenKind Display + parse_type_expr edges ----

    #[test]
    fn token_text_all_kinds() {
        // The 	oken_text method is used to build type-annotation
        // source strings. Cover every TokenKind arm.
        let p = parser_for_type_test(vec![], "t.wll");
        let cases: Vec<(TokenKind, &str)> = vec![
            (TokenKind::Ident("foo".into()), "foo"),
            (TokenKind::Integer(42), "42"),
            (TokenKind::Float(1.5), "1.5"),
            (TokenKind::StringLit("s".into()), "\"s\""),
            (TokenKind::True, "TRUE"),
            (TokenKind::False, "FALSE"),
            (TokenKind::Null, "NULL"),
            (TokenKind::Let, "LET"),
            (TokenKind::Fun, "FUN"),
            (TokenKind::Return, "RETURN"),
            (TokenKind::If, "IF"),
            (TokenKind::While, "WHILE"),
            (TokenKind::For, "FOR"),
            (TokenKind::Break, "BREAK"),
            (TokenKind::Continue, "CONTINUE"),
            (TokenKind::Class, "CLASS"),
            (TokenKind::New, "NEW"),
            (TokenKind::This, "THIS"),
            (TokenKind::Ok, "OK"),
            (TokenKind::Err, "ERR"),
            (TokenKind::Panic, "PANIC"),
            (TokenKind::Try, "TRY"),
            // [v0.12.0 / R-4] `IS_OK` / `IS_ERR` / `OR_DIE` **不是**关键字
            // (规范 §1.4 的关键字表只有 15 个)⇒ 词法层按普通标识符处理 ⇒
            // 关键字表里**没有**它们。
            (TokenKind::Import, "IMPORT"),
            (TokenKind::Export, "EXPORT"),
            (TokenKind::LParen, "("),
            (TokenKind::RParen, ")"),
            (TokenKind::LBracket, "["),
            (TokenKind::RBracket, "]"),
            (TokenKind::Comma, ","),
            (TokenKind::Semicolon, ";"),
            (TokenKind::Colon, ":"),
            (TokenKind::Dot, "."),
            (TokenKind::Plus, "+"),
            (TokenKind::Minus, "-"),
            (TokenKind::Star, "*"),
            (TokenKind::Slash, "/"),
            (TokenKind::Percent, "%"),
            (TokenKind::EqEq, "=="),
            (TokenKind::BangEq, "!="),
            (TokenKind::Lt, "<"),
            (TokenKind::Gt, ">"),
            (TokenKind::LtEq, "<="),
            (TokenKind::GtEq, ">="),
            (TokenKind::AmpAmp, "&&"),
            (TokenKind::PipePipe, "||"),
            (TokenKind::Bang, "!"),
            (TokenKind::Eof, "<eof>"),
        ];
        for (kind, expected) in cases {
            let got = p.token_text(&kind);
            assert_eq!(got, expected, "for {:?}", kind);
        }
    }

    // ---- TypeExprParser edge cases ----

    /// Build a Parser from a token stream so we can call
    /// parse_type_expr_from_pieces directly without going through
    /// the full parse() entry point.
    fn parser_for_type_test(toks: Vec<wlwl_lexer::Token>, file: &str) -> Parser {
        Parser {
            toks,
            pos: 0,
            file: file.to_string(),
            source: String::new(),
            warnings: Vec::new(),
            // [v0.10.1 / R10-021] 这条测试只调 `parse_type_expr_from_pieces`,
            // 走不到 SEALED 的位置判据;给个安全的默认值。
            module_top: false,
        }
    }

    #[test]
    fn type_expr_parser_array_with_element() {
        // ARRAY[INTEGER] -> TypeExpr::Array
        let p = parser_for_type_test(vec![], "t.wll");
        let pieces = vec![
            "ARRAY".to_string(),
            "[".to_string(),
            "INTEGER".to_string(),
            "]".to_string(),
        ];
        let result = p.parse_type_expr_from_pieces(&pieces, 1, 1).unwrap();
        match result {
            wlwl_ast::TypeExpr::Array { element, .. } => match *element {
                wlwl_ast::TypeExpr::Ident { name, .. } => assert_eq!(name, "INTEGER"),
                _ => panic!("expected Ident inside Array"),
            },
            _ => panic!("expected Array, got {:?}", result),
        }
    }

    #[test]
    fn type_expr_parser_generic_one_arg() {
        // OK[INTEGER] -> Generic { name: "OK", args: [Ident("INTEGER")] }
        let p = parser_for_type_test(vec![], "t.wll");
        let pieces = vec![
            "OK".to_string(),
            "[".to_string(),
            "INTEGER".to_string(),
            "]".to_string(),
        ];
        let result = p.parse_type_expr_from_pieces(&pieces, 1, 1).unwrap();
        match result {
            wlwl_ast::TypeExpr::Generic { name, args, .. } => {
                assert_eq!(name, "OK");
                assert_eq!(args.len(), 1);
            }
            _ => panic!("expected Generic, got {:?}", result),
        }
    }

    #[test]
    fn type_expr_parser_generic_multi_args() {
        // DICT[STRING, INTEGER] -> Generic with 2 args
        let p = parser_for_type_test(vec![], "t.wll");
        let pieces = vec![
            "DICT".to_string(),
            "[".to_string(),
            "STRING".to_string(),
            ",".to_string(),
            "INTEGER".to_string(),
            "]".to_string(),
        ];
        let result = p.parse_type_expr_from_pieces(&pieces, 1, 1).unwrap();
        match result {
            wlwl_ast::TypeExpr::Generic { name, args, .. } => {
                assert_eq!(name, "DICT");
                assert_eq!(args.len(), 2);
            }
            _ => panic!("expected Generic, got {:?}", result),
        }
    }

    #[test]
    fn type_expr_parser_plain_ident() {
        // INTEGER -> TypeExpr::Ident (no brackets)
        let p = parser_for_type_test(vec![], "t.wll");
        let pieces = vec!["INTEGER".to_string()];
        let result = p.parse_type_expr_from_pieces(&pieces, 1, 1).unwrap();
        match result {
            wlwl_ast::TypeExpr::Ident { name, .. } => assert_eq!(name, "INTEGER"),
            _ => panic!("expected Ident"),
        }
    }

    #[test]
    fn type_expr_parser_non_ident_head_errors_with_e0010() {
        // A non-ident head (e.g. 42) is a parse error. P3-010
        // fixed parse_type_expr_from_pieces to propagate parse_expr
        // errors via ? instead of silently wrapping them.
        let p = parser_for_type_test(vec![], "t.wll");
        let pieces = vec!["42".to_string()];
        let err = p.parse_type_expr_from_pieces(&pieces, 1, 1).unwrap_err();
        assert_eq!(err.diagnostic().code, EC::E0010);
    }

    #[test]
    fn type_expr_parser_missing_bracket_yields_ident() {
        // A bare ident like OK (no trailing [...]) parses as
        // a plain TypeExpr::Ident. The bracketed form is optional.
        let p = parser_for_type_test(vec![], "t.wll");
        let pieces = vec!["OK".to_string()];
        let result = p.parse_type_expr_from_pieces(&pieces, 1, 1).unwrap();
        match result {
            wlwl_ast::TypeExpr::Ident { name, .. } => assert_eq!(name, "OK"),
            other => panic!("expected Ident, got {:?}", other),
        }
    }

    #[test]
    fn type_expr_parser_bad_separator_errors_with_e0012() {
        // OK[INTEGER INTEGER] (missing comma) is a parse error.
        // P3-010 ensures this propagates instead of being swallowed.
        let p = parser_for_type_test(vec![], "t.wll");
        let pieces = vec![
            "OK".to_string(),
            "[".to_string(),
            "INTEGER".to_string(),
            "INTEGER".to_string(),
            "]".to_string(),
        ];
        let err = p.parse_type_expr_from_pieces(&pieces, 1, 1).unwrap_err();
        assert_eq!(err.diagnostic().code, EC::E0012);
    }

    #[test]
    fn type_expr_parser_leftover_pieces_errors_with_e0010() {
        // ARRAY followed by something that isn't [ is a parse error
        // (P3-010 made this strict; before, the leftover was wrapped
        // silently into a Generic).
        let p = parser_for_type_test(vec![], "t.wll");
        let pieces = vec!["ARRAY".to_string(), "EXTRA".to_string()];
        let err = p.parse_type_expr_from_pieces(&pieces, 1, 1).unwrap_err();
        assert_eq!(err.diagnostic().code, EC::E0010);
    }

    // ---- parse_paren_block ----

    #[test]
    fn parse_paren_block_single_expr() {
        // (x) where x is an ident -> bare ident
        let e = parse("(x);", "t.wll").unwrap();
        match e {
            Expr::Var(name, _) => assert_eq!(name, "x"),
            other => panic!("expected Var, got {:?}", other),
        }
    }

    // ---- parse_import error edges ----

    #[test]
    fn parse_import_name_list_uses_ident_for_bare_name() {
        // A bare identifier in the name list is treated as a string.
        // IMPORT("m", [foo]) where foo is unquoted.
        let e = parse(r###"IMPORT("m", [foo]);"###, "t.wll").unwrap();
        match e {
            Expr::Import { names, .. } => {
                assert_eq!(names.len(), 1);
                assert_eq!(names[0].name, "foo");
            }
            _ => panic!("expected Import"),
        }
    }

    #[test]
    fn parse_import_name_list_uses_string_lit() {
        // The string-form: IMPORT("m", ["foo"])
        let e = parse(r###"IMPORT("m", ["foo"]);"###, "t.wll").unwrap();
        match e {
            Expr::Import { names, .. } => {
                assert_eq!(names.len(), 1);
                assert_eq!(names[0].name, "foo");
            }
            _ => panic!("expected Import"),
        }
    }

    #[test]
    fn parse_import_missing_path_is_e0043() {
        // IMPORT without a string literal path -> E0043
        let err = parse("IMPORT(123);", "t.wll").unwrap_err();
        assert_eq!(err.diagnostic().code, EC::E0043);
    }

    // ---- parse_for error path ----

    #[test]
    fn parse_for_non_ident_var_is_e0010() {
        // FOR(123, [...], body) -> E0010
        let err = parse("FOR(123, [1], PRINT(1));", "t.wll").unwrap_err();
        assert_eq!(err.diagnostic().code, EC::E0010);
    }

    // ---- parse_let error paths ----

    // ---- P4-A3: destructure pattern parser (spec v0.4 Sec. 7.5) ----

    #[test]
    fn parse_let_array_pattern_produces_let_pattern() {
        let e = parse("LET([a, b], [1, 2]);", "t.wll").unwrap();
        match e {
            Expr::LetPattern { pattern, .. } => match *pattern {
                Pattern::Array(items, rest, _) => {
                    assert_eq!(items.len(), 2);
                    assert!(rest.is_none());
                }
                other => panic!("expected array pattern, got {:?}", other),
            },
            other => panic!("expected LetPattern, got {:?}", other),
        }
    }

    #[test]
    fn parse_let_array_pattern_with_rest() {
        let e = parse("LET([head, *rest], [1, 2, 3]);", "t.wll").unwrap();
        match e {
            Expr::LetPattern { pattern, .. } => match *pattern {
                Pattern::Array(items, rest, _) => {
                    assert_eq!(items.len(), 1);
                    assert!(rest.is_some(), "*rest should be captured");
                }
                other => panic!("expected array pattern, got {:?}", other),
            },
            other => panic!("expected LetPattern, got {:?}", other),
        }
    }

    #[test]
    fn parse_let_wildcard_pattern() {
        let e = parse("LET([_, x, _], [1, 2, 3]);", "t.wll").unwrap();
        match e {
            Expr::LetPattern { pattern, .. } => match *pattern {
                Pattern::Array(items, _, _) => {
                    assert_eq!(items.len(), 3);
                    assert!(matches!(items[0], Pattern::Wildcard(_)));
                    assert!(matches!(items[1], Pattern::Ident(_, _)));
                    assert!(matches!(items[2], Pattern::Wildcard(_)));
                }
                other => panic!("expected array pattern, got {:?}", other),
            },
            other => panic!("expected LetPattern, got {:?}", other),
        }
    }

    #[test]
    fn parse_let_dict_pattern() {
        let e = parse("LET([\"k\": v], [\"k\": 1]);", "t.wll").unwrap();
        match e {
            Expr::LetPattern { pattern, .. } => match *pattern {
                Pattern::Dict(entries, _) => {
                    assert_eq!(entries.len(), 1);
                    let (k, v) = &entries[0];
                    match k {
                        Expr::Literal(Literal::String(s), _) => assert_eq!(s, "k"),
                        other => panic!("expected StringLit key, got {:?}", other),
                    }
                    assert!(matches!(v, Pattern::Ident(_, _)));
                }
                other => panic!("expected dict pattern, got {:?}", other),
            },
            other => panic!("expected LetPattern, got {:?}", other),
        }
    }

    #[test]
    fn parse_let_bare_ident_still_produces_let() {
        // Backwards compat: `LET(x, 1)` -> Expr::Let (not LetPattern)
        let e = parse("LET(x, 1);", "t.wll").unwrap();
        assert!(
            matches!(e, Expr::Let { ref name, .. } if name == "x"),
            "expected Expr::Let, got {:?}",
            e
        );
    }

    #[test]
    fn parse_let_dict_pattern_with_multiple_keys() {
        let e = parse("LET([\"a\": x, \"b\": y], [\"a\": 1, \"b\": 2]);", "t.wll").unwrap();
        match e {
            Expr::LetPattern { pattern, .. } => match *pattern {
                Pattern::Dict(entries, _) => {
                    assert_eq!(entries.len(), 2);
                }
                other => panic!("expected dict pattern, got {:?}", other),
            },
            other => panic!("expected LetPattern, got {:?}", other),
        }
    }

    #[test]
    fn parse_let_array_pattern_with_type_annotation() {
        // A type annotation on a non-Ident pattern keeps the
        // LetPattern path (does not collapse to Expr::Let).
        let e = parse("LET([a, b]: ARRAY[INTEGER], [1, 2]);", "t.wll").unwrap();
        match e {
            Expr::LetPattern {
                pattern,
                type_annotation,
                ..
            } => {
                assert!(matches!(*pattern, Pattern::Array(_, None, _)));
                assert!(type_annotation.is_some());
            }
            other => panic!("expected LetPattern with annotation, got {:?}", other),
        }
    }

    #[test]
    fn parse_let_empty_array_pattern() {
        let e = parse("LET([], arr);", "t.wll").unwrap();
        match e {
            Expr::LetPattern { pattern, .. } => match *pattern {
                Pattern::Array(items, None, _) => assert!(items.is_empty()),
                other => panic!("expected empty array pattern, got {:?}", other),
            },
            other => panic!("expected LetPattern, got {:?}", other),
        }
    }

    #[test]
    fn parse_let_dict_pattern_wildcard_key_is_e0010() {
        // Wildcard `_` is not a valid dict-pattern key.
        let err = parse("LET([_: v], [\"x\": 1]);", "t.wll").unwrap_err();
        assert_eq!(err.diagnostic().code, EC::E0010);
    }

    #[test]
    fn parse_let_rest_must_be_last() {
        // Pattern is `[*rest, a]` -- *rest is not the last slot.
        // The parser refuses this with E0010 because after the
        // leading `*`, the next token must start a pattern, and
        // `,` is not a valid pattern start.
        let err = parse("LET([*rest, a], [1, 2, 3]);", "t.wll").unwrap_err();
        assert_eq!(err.diagnostic().code, EC::E0010);
    }

    #[test]
    fn parse_let_nested_pattern() {
        let e = parse("LET([[a, b], [c, d]], [[1, 2], [3, 4]]);", "t.wll").unwrap();
        match e {
            Expr::LetPattern { pattern, .. } => match *pattern {
                Pattern::Array(items, None, _) => {
                    assert_eq!(items.len(), 2);
                    assert!(matches!(items[0], Pattern::Array(_, None, _)));
                    assert!(matches!(items[1], Pattern::Array(_, None, _)));
                }
                other => panic!("expected nested array pattern, got {:?}", other),
            },
            other => panic!("expected LetPattern, got {:?}", other),
        }
    }

    #[test]
    fn parse_let_non_ident_name_is_e0010() {
        // LET(123, 1) -> E0010
        let err = parse("LET(123, 1);", "t.wll").unwrap_err();
        assert_eq!(err.diagnostic().code, EC::E0010);
    }
    /// [REVIEW P0-3] `SEALED` 是**标识符**而不是关键字,所以 v0.9 允许
    /// 用户自己定义一个叫 `SEALED` 的函数。修复前 `SEALED(...)` 会被
    /// 无条件劫持进声明路径,这类程序直接变成硬解析错 —— 破坏本版
    /// 「任何 v0.9 程序默认可观察行为不变」的承诺。
    ///
    /// 两条机制各挡一半:三词前瞻(`SEALED` `(` 后面不是 `[` 就不是声明)
    /// 挡掉标量实参;失败回退(声明解析不过就重当普通调用)挡掉
    /// `SEALED([1,2,3])` 这种"长得像名字列表但其实是数组字面量"的。
    #[test]
    fn a_user_defined_sealed_function_is_still_callable() {
        // 标量实参:前瞻就放行了。
        let e = parse("PRINT(SEALED(41));", "t.wll").unwrap();
        match &e {
            Expr::Call { name, args, .. } => {
                assert_eq!(name, "PRINT");
                match &args[0] {
                    Expr::Call { name, args, .. } => {
                        assert_eq!(name, "SEALED", "must stay an ordinary call");
                        assert!(matches!(&args[0], Expr::Literal(Literal::Integer(41), _)));
                    }
                    other => panic!("expected a SEALED call, got {:?}", other),
                }
            }
            other => panic!("expected a call, got {:?}", other),
        }
    }

    /// [REVIEW P0-3] 数组字面量实参:过了前瞻,但不是名字列表,必须靠
    /// 失败回退救回来。
    #[test]
    fn sealed_called_with_an_array_literal_is_not_a_declaration() {
        let e = parse("PRINT(SEALED([1, 2, 3]));", "t.wll").unwrap();
        match &e {
            Expr::Call { name, args, .. } => {
                assert_eq!(name, "PRINT");
                assert!(
                    matches!(&args[0], Expr::Call { name, .. } if name == "SEALED"),
                    "SEALED([1,2,3]) must be a call, got {:?}",
                    args[0]
                );
            }
            other => panic!("expected a call, got {:?}", other),
        }
    }

    /// [REVIEW P0-3] 对照组:真正的 `SEALED` 声明**仍**被识别成声明 ——
    /// 防止上面两条把声明语法一并放跑。
    #[test]
    fn a_real_sealed_declaration_still_parses_as_a_declaration() {
        let e = parse(r#"SEALED(["add", "PI"]);"#, "t.wll").unwrap();
        match e {
            Expr::Sealed { names, .. } => assert_eq!(names.len(), 2),
            other => panic!("expected SEALED, got {:?}", other),
        }
    }

    // ---- v0.10.1 / R10-021 ---------------------------------------------

    /// [R10-021] `SEALED` 出现在**表达式位置**必须回退成普通调用。
    ///
    /// spec §9.1:「`ModuleDecl` 只出现在模块顶层,不作为 `Expression`」。
    /// 修之前完全不看位置,于是下面这四种全被当成模块声明接受并求值为
    /// `NULL` —— 程序里那条声明凭空消失,rc 还是 0。
    ///
    /// 回退的落点是「普通调用」而不是硬失败,这是 c0d8652(R10-003)定的
    /// 不变式:「没有任何 `SEALED` 形态会让 parser 硬失败」。所以这里
    /// 解析**成功**,只是产出的不是 `Expr::Sealed`。
    #[test]
    fn r10_021_sealed_in_an_expression_position_is_not_a_declaration() {
        for src in [
            r#"PRINT(SEALED(["x"]));"#,
            r#"LET(v, SEALED(["x"]));"#,
            r#"IF(TRUE, SEALED(["x"]), 0);"#,
            r#"LET(f, FUN((), SEALED(["x"])));"#,
            r#"[SEALED(["x"])];"#,
        ] {
            let e = parse(src, "t.wll").unwrap_or_else(|err| {
                panic!("must still parse (fall back, not fail): {src} -> {err:?}")
            });
            // 整棵树里不许出现 `Sealed`。
            fn has_sealed(e: &Expr) -> bool {
                match e {
                    Expr::Sealed { .. } => true,
                    Expr::Block { exprs, .. } => exprs.iter().any(has_sealed),
                    Expr::Call { args, .. } => args.iter().any(has_sealed),
                    Expr::Let { value, .. } => has_sealed(value),
                    Expr::LetPattern { value, .. } => has_sealed(value),
                    Expr::Fun { body, .. } => has_sealed(body),
                    Expr::If {
                        then_branch,
                        else_branch,
                        ..
                    } => has_sealed(then_branch) || else_branch.as_deref().is_some_and(has_sealed),
                    Expr::Array { items, .. } => items.iter().any(has_sealed),
                    _ => false,
                }
            }
            assert!(
                !has_sealed(&e),
                "a SEALED in expression position must not become a declaration: {src}"
            );
        }
    }

    /// [R10-021] 对照组:真正的声明在各种位置都**仍是**声明。
    #[test]
    fn r10_021_sealed_at_statement_level_is_still_a_declaration() {
        fn has_sealed(e: &Expr) -> bool {
            match e {
                Expr::Sealed { .. } => true,
                Expr::Block { exprs, .. } => exprs.iter().any(has_sealed),
                Expr::Call { args, .. } => args.iter().any(has_sealed),
                Expr::Let { value, .. } => has_sealed(value),
                Expr::Fun { body, .. } => has_sealed(body),
                _ => false,
            }
        }
        for src in [
            r#"SEALED(["add"]);"#,
            r#"SEALED(["add"])"#, // 文件末尾,没有收尾分号
            r#"PRINT(1); SEALED(["add"]); PRINT(2);"#,
        ] {
            let e = parse(src, "t.wll").unwrap_or_else(|err| {
                panic!("a statement-level SEALED must parse: {src} -> {err:?}")
            });
            // 单语句程序不会包成 `Block`,所以递归找而不是匹配顶层形状。
            assert!(
                has_sealed(&e),
                "a statement-level SEALED must stay a declaration: {src}"
            );
        }
    }

    // ---- v0.10.1 / R10-025 · R10-026 -----------------------------------

    /// [R10-025] 类型约束**不可右嵌套**。
    ///
    /// 规范文法(附录 A)`BoundedVar = identifier ":" Type`,`Type` 本身不含
    /// `:`。旧实现递归解析 bound,`T: A: B` 一路递归**静默通过**,造出一个
    /// 约束套约束的伪类型。
    #[test]
    fn r10_025_a_type_constraint_may_not_be_nested() {
        for bad in [
            "LET(f, FUN((a: T: Comparable: Integer) : INTEGER, 0));",
            "LET(x: T: A: B, 1);",
            // 嵌套藏在方括号里也照样拒绝。
            "LET(f, FUN((a: ARRAY[T: Comparable: Integer]) : INTEGER, 0));",
        ] {
            let err = parse(bad, "t.wll").expect_err("a nested constraint must be rejected");
            let text = format!("{err:?}");
            assert!(
                text.contains("E0010"),
                "nested constraint must be E0010, got: {text}"
            );
            assert!(
                text.contains("may not be nested"),
                "the message must say what is wrong: {text}"
            );
        }
    }

    /// [R10-025] 单层约束不受影响 —— 对照组,守住上面那条不是「一刀切」。
    #[test]
    fn r10_025_a_single_constraint_still_parses() {
        for ok in [
            "LET(f, FUN((a: T: Comparable) : INTEGER, 0));",
            "LET(f, FUN((a: ARRAY[T: Comparable]) : INTEGER, 0));",
            "LET(x: T: Comparable, 1);",
        ] {
            parse(ok, "t.wll")
                .unwrap_or_else(|e| panic!("a single constraint must still parse: {ok} -> {e:?}"));
        }
    }

    /// [R10-026] 类型注解里的**非 ASCII** 标识符。
    ///
    /// lexer 侧 P3-011 §3.1 早就支持中文标识符,但类型层这个 `is_ident`
    /// 只认 ASCII,于是同一个 token 在值位置认得、在类型注解位置报
    /// `E0010: expected type expression`。
    #[test]
    fn r10_026_type_annotations_accept_non_ascii_identifiers() {
        for src in [
            "LET(x: 整数, 1); PRINT(x);",
            "LET(f, FUN((名字: 整数) : 整数, 名字)); PRINT(f(1));",
            "LET(x: Ω, 1);",
        ] {
            parse(src, "t.wll").unwrap_or_else(|e| {
                panic!("non-ASCII type annotation must parse: {src}\n  got: {e:?}")
            });
        }
    }

    /// [R10-026] 仍然要拒绝的不是标识符的东西 —— 对照组。
    ///
    /// 只覆盖**首 token 就不是标识符**的情形。`LET(x: 整数 + 1, 1)` 这种
    /// 「合法头 + 尾随垃圾」走的是解析器既有的兜底吸收(收成空 args 的
    /// `Generic`),那是 R10-040 记录的规范 / 实现漂移,不属于本条。
    #[test]
    fn r10_026_non_identifiers_are_still_rejected_in_type_position() {
        for bad in ["LET(x: 1, 1);", "LET(x: , 1);", "LET(x: +, 1);"] {
            assert!(
                parse(bad, "t.wll").is_err(),
                "this is not a type name and must stay rejected: {bad}"
            );
        }
    }
}
