//! WLWL abstract syntax tree.
//!
//! Phase 3 adds v0.3 `Sec. 2.4` type-annotation syntax slots.
//! Annotations are **parsed but not checked**; they are stored as
//! raw text on the AST so AI tools and future checkers can consume
//! them.

use serde::{Deserialize, Serialize};

pub mod sha256;
pub mod source;
pub mod stable;

/// Source code location (file + line/column spans).
///
/// Required by v0.3 `Sec. 14.2` -- every diagnostic must carry precise location.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub file: String,
    pub line_start: u32,
    pub col_start: u32,
    pub line_end: u32,
    pub col_end: u32,
}

impl Span {
    pub fn new(file: impl Into<String>, line_start: u32, col_start: u32) -> Self {
        Self {
            file: file.into(),
            line_start,
            col_start,
            line_end: line_start,
            col_end: col_start,
        }
    }

    pub fn dummy() -> Self {
        Self {
            file: "<unknown>".into(),
            line_start: 0,
            col_start: 0,
            line_end: 0,
            col_end: 0,
        }
    }
}

/// Literal value (v0.3 `Sec. 4`; v0.6 `Sec. 1.8` adds interpolation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Literal {
    Integer(i64),
    Float(f64),
    /// Plain string with no `${...}` interpolation (v0.3 `Sec. 4`).
    String(String),
    /// v0.6 `Sec. 1.8`: string literal with one or more `${expr}`
    /// interpolation segments. Text segments alternate with expression
    /// segments. Always at least one part.
    ///
    /// ⚠ **[SR-028 · 2026-12-08] 此前这里写着「单文本退化形态由解析器归一成
    /// `Literal::String`」—— 那是**错的**。**实测**：`wlwl-parser` 的
    /// `parse_string` **始终**产出 `Literal::Interpolated`，它自己的文档明写
    /// 「single-text degenerate case is preserved as-is」⇒ 单文本形态
    /// **原样保留**，不会被归一。这条失真已订正（照旧写法，读 AST 的人会以为
    /// 单文本插值这种形态根本不存在）。
    ///
    /// ⚠ **它没有源码形态**：`${…}` 里是完整表达式，要渲染成源码得有一整套
    /// 表达式打印器 ⇒ [`Literal::to_source`] 对它返回 `None`（规范形式由
    /// `wlwl-formatter` 产出）。
    Interpolated(Vec<StrPart>),
    Boolean(bool),
    Null,
}

/// A segment of an interpolated string literal (v0.6 `Sec. 1.8`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StrPart {
    /// Literal text between interpolation points (or before/after).
    Text(String),
    /// An interpolated expression, evaluated and rendered with `STR`.
    Expr(Box<Expr>),
}

/// Structured type expression (v0.3 `Sec. 2.4`).
///
/// **实测得到的语法**（`wlwl-parser` 的 `parse_type_annotation` /
/// `parse_type_expr_from_pieces`）—— **尖括号不是**类型表达式的语法
/// （词法层不认 `<` ⇒ 尖括号写法再解析直接 `E0010`，`wlwl-parser` 自己的
/// 注释就记着这个坑）：
/// ```text
/// type_expr  ::= IDENT                        // `INTEGER`, `FLOAT`, `BOOLEAN`, ...
///             |  "ARRAY" "[" type_expr "]"
///             |  IDENT "[" type_expr ("," type_expr)* "]"   // `DICT`, `OK`, `ERR`, ...
///             |  IDENT ":" type_expr           // v0.10 的受约束类型变量 `T: Comparable`
/// ```
///
/// The named forms are `Array { element }` and `Generic { name, args }`;
/// bare identifiers are `Ident { name }`; the constrained form is
/// `Bounded { name, bound }` (v0.10 Step 9).
///
/// ⚠ **[SR-028 · 2026-12-08] 这段注释此前写的是「Phase 3 → post-Phase 4」
/// 的阶段叙事 + **尖括号**文法 —— 两处都失真**：阶段号早已过期（本形状现在
/// 服务的是 v0.10 静态契约层的运行期那一层），尖括号从来不是本语言的类型
/// 语法。
///
/// ⚠ **函数类型在这个形状里表达不了**：`FUN((a: INTEGER) : INTEGER, ...)`
/// 是 v0.10 静态契约层的语法，由 `wlwl_types::Ty` 承载（那边的 `Display`
/// 才是**可往返**的渲染）⇒ 本形状只覆盖运行期类型标注。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TypeExpr {
    Ident {
        name: String,
        span: Span,
    },
    Array {
        element: Box<TypeExpr>,
        span: Span,
    },
    Generic {
        name: String,
        args: Vec<TypeExpr>,
        span: Span,
    },
    /// v0.10 Step 9(计划书 §5.2 P1-2,决策 D-5)**显式约束**的类型变量:
    /// `T: Comparable`。
    ///
    /// 这是 v0.10 **唯一一处真正的语法面扩张** —— 约束的 `:` 出现在方括号
    /// 内部,所以 `parse_braced` 必须从「只认 `,` 与 `]`」放宽到也认 `:`。
    /// 换来的东西是**编译期的实例化错误**:泛型参数被填进一个不满足约束
    /// 的类型时立刻报出来,而不是等到运行期比较算子抛 `E0030`。
    ///
    /// 约束只挂在**裸标识符**上 —— 给已知具体类型加约束(`INTEGER: Comparable`)
    /// 是无意义的(parser 层就报错),见 `wlwl-parser` 的 `parse_braced`。
    /// 求值语义**完全不变**:类型变量在运行期擦除,`Value` 模型一个字节都不动。
    Bounded {
        /// 变量名
        name: String,
        /// 约束(一个类型名,如 `Comparable` → 静态层的 `Ty::Named`)
        bound: Box<TypeExpr>,
        span: Span,
    },
}

impl TypeExpr {
    pub fn span(&self) -> &Span {
        match self {
            TypeExpr::Ident { span, .. } => span,
            TypeExpr::Array { span, .. } => span,
            TypeExpr::Generic { span, .. } => span,
            TypeExpr::Bounded { span, .. } => span,
        }
    }

    /// Render back to source text (round-trips the parser for
    /// stable, readable snapshots). Not used for any semantic check
    /// -- the runtime ignores type annotations.
    ///
    /// ⚠ **[SR-028 · 2026-12-08] 此前这里渲染的是**尖括号**
    /// （`ARRAY<INTEGER>`）—— 那**不是**本语言的类型语法 ⇒ 渲染结果
    /// **不可再解析**（`wlwl-parser` 自己的注释就记着这个坑：再 parse
    /// 直接 `E0010`）⇒ 现在改成**方括号**（`ARRAY[INTEGER]`），
    /// 渲染结果与解析器**同形**。
    ///
    /// ⚠ **函数类型仍不在这个形状里**（`FUN((a: INTEGER) : INTEGER, ...)`
    /// 属于 v0.10 静态契约层，由 `wlwl_types::Ty` 承载）。
    pub fn display(&self) -> String {
        match self {
            TypeExpr::Ident { name, .. } => name.clone(),
            TypeExpr::Array { element, .. } => {
                format!("ARRAY[{}]", element.display())
            }
            TypeExpr::Generic { name, args, .. } => {
                let parts: Vec<String> = args.iter().map(|a| a.display()).collect();
                format!("{}[{}]", name, parts.join(", "))
            }
            // [v0.10 Step 9] 带约束的变量 `T: Comparable` —— 约束语法
            // 本身就是 `:`（`parse_braced` 认 `:`）⇒ 与解析器同形。
            TypeExpr::Bounded { name, bound, .. } => {
                format!("{}: {}", name, bound.display())
            }
        }
    }
}

/// A type annotation (`name: Type` per v0.3 `Sec. 2.4`). Wraps a
/// `TypeExpr` together with the source span the annotation
/// occupied; only the parsed `expr` is meaningful, the `text`
/// field stays for back-compat with older snapshots / docs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypeAnnotation {
    pub expr: TypeExpr,
    pub span: Span,
    /// Raw source text of the annotation, kept so a diagnostic can
    /// show "expected INTEGER, got ARRAY\[`INTEGER`\]" without re-deriving
    /// the original source slice.
    pub text: String,
}

impl TypeAnnotation {
    pub fn new(expr: TypeExpr, text: String, span: Span) -> Self {
        Self { expr, span, text }
    }
}

/// One parameter of a `FUN` literal (v0.3 `Sec. 8.2` plus `Sec. 2.4`
/// per-param annotation support; P3-011 adds default and rest).
///
/// ⚠ **[SR-028 · 2026-12-08] 这是**诊断用**显示，**不是源码**。**
///
/// 修复前它输出的东西**长得像源码但不是源码**：字符串**不转义**
/// （值 `a"b` ⇒ 输出 `"a"b"` ⇒ 不可再解析），插值走 Rust 的 `{:#?}`
/// （多行 Debug 文本 ⇒ 与 wlwl 语法毫无关系）⇒ 消费方很容易把它当源码用
/// ⇒ 现在**降级为 Debug 别名**（形状一眼可辨：诊断用，不是源码）。
///
/// 要**可再解析的源码形态**请用 [`Literal::to_source`]（规范形式由
/// `wlwl-formatter` 产出）。
impl std::fmt::Display for Literal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self)
    }
}

impl Literal {
    /// 该字面量的**源码形态**（能被解析器读回成**同一个值**）。
    ///
    /// ⚠ **同一个节点**只在非负数上成立：语言核心册 §1.6 的实现注写明前导
    /// 符号字面量 `-x` 在语法分析阶段被改写成 `-(0, x)` ⇒ 负数的源码形态读
    /// 回来是**一元减号调用**（值相同、节点不同）。
    ///
    /// `None` = 该字面量**没有**源码形态：`Interpolated`（插值里是完整
    /// 表达式）与 `NaN`（词法层产不出）⇒ 见 [`crate::source`] 的三条不变量。
    pub fn to_source(&self) -> Option<String> {
        source::literal_to_source(self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunParam {
    pub name: String,
    /// Optional `name: Type` annotation. Runtime semantics: ignored
    /// (Transient v0.3). The annotation is preserved on the AST so
    /// tools / docs / future strict-mode can use it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_annotation: Option<TypeAnnotation>,
    /// Optional default expression (`name = expr`, spec §8.2). P3-011.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_expr: Option<Box<Expr>>,
    /// `*rest` variadic tail marker (spec §8.2). P3-011.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_rest: bool,
    pub span: Span,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl FunParam {
    pub fn new(name: String, span: Span) -> Self {
        Self {
            name,
            type_annotation: None,
            default_expr: None,
            is_rest: false,
            span,
        }
    }
}

/// One entry in an `IMPORT(path, names, ...)` call (v0.3 `Sec. 13.3`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportName {
    pub name: String,
    pub alias: Option<String>,
    pub span: Span,
}

impl ImportName {
    pub fn local_name(&self) -> &str {
        self.alias.as_deref().unwrap_or(self.name.as_str())
    }
}

/// Destructuring pattern used in `LET` first-arg form (v0.4 `Sec. 7.5`)
/// and `MATCH` clauses (v0.4 `Sec. 7.6`).
///
/// Patterns reuse the ARRAY / DICT literal shape from `Expr`, but the
/// leaf forms diverge: `Ident` binds a name, `Wildcard` matches anything
/// and binds nothing, `Literal` matches a literal value with `==`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Pattern {
    /// Bind a new name (e.g. `a` in `[a, b]`).
    Ident(String, Span),
    /// Wildcard (e.g. `_`); matches anything, binds nothing.
    Wildcard(Span),
    /// Literal equality match (e.g. `1`, `"foo"`, `TRUE`, `NULL`).
    /// Used by `MATCH` clauses (`Sec. 7.6`); not produced by `LET`
    /// destructuring in v0.4, but kept on the shared AST type.
    Literal(Literal, Span),
    /// Array pattern (e.g. `[a, b]`, `[head, *rest]`, `[_, x, _]`).
    /// The optional trailing `rest` captures the remaining elements
    /// as a new ARRAY. `rest` must be the last slot if present.
    Array(Vec<Pattern>, Option<Box<Pattern>>, Span),
    /// Dict pattern (e.g. `["x": x, "y": y]`, `["name": n]`).
    /// Each entry is `(key_expr, sub_pattern)`. Keys are typically
    /// string / integer literals per `Sec. 7.5`; the AST accepts any
    /// `Expr` so MATCH (`Sec. 7.6`) can use the same machinery later.
    Dict(Vec<(Expr, Pattern)>, Span),
    /// Constructor pattern (e.g. \OK(x)\, \ERR(e)\). v0.4 \Sec. 7.6    /// currently accepts only \OK\ and \ERR\ (Sec. 2.2.1); other names
    /// are rejected at runtime with E0026. The inner pattern is matched
    /// against the inner value of the \RESULT\ variant.
    Constructor {
        name: String,
        inner: Box<Pattern>,
        span: Span,
    },
}

/// A single MATCH clause (v0.4 \Sec. 7.6\).
///
/// \ody\ is the expression evaluated when \pattern\ matches the
/// scrutinee. The clause span covers the whole \[pattern, body]\ form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchClause {
    pub pattern: Pattern,
    pub body: Box<Expr>,
    pub span: Span,
}

/// Expression node (Phase 3 -- with type-annotation slots).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Expr {
    // Sec. 4 Literals
    Literal(Literal, Span),
    // Sec. 5.2 Variable reference
    Var(String, Span),
    // Sec. 5.2 / Sec. 8.3 Function call.
    Call {
        name: String,
        args: Vec<Expr>,
        span: Span,
    },
    // Sec. 5.3 / Sec. 6 Block expression
    Block {
        exprs: Vec<Expr>,
        span: Span,
    },
    // Sec. 10.1 Array literal
    Array {
        items: Vec<Expr>,
        span: Span,
    },
    // Sec. 10.2 Dict literal
    Dict {
        entries: Vec<(Expr, Expr)>,
        span: Span,
    },
    // Sec. 6.1 LET binding (v0.3 Sec. 2.4: optional annotation;
    // v0.6 Sec. 3.1: optional `MUT` flag for mutable binding).
    Let {
        name: String,
        /// v0.6 Sec. 3.1: `true` when the binding was written as
        /// `LET MUT(name, value)`. Defaults to `false` for plain
        /// `LET(name, value)` so older snapshots still deserialize.
        #[serde(default)]
        mut_: bool,
        type_annotation: Option<TypeAnnotation>,
        value: Box<Expr>,
        span: Span,
    },
    // v0.4 Sec. 7.5 destructuring LET: `LET([a, b], arr)` /
    // `LET(["k": v], dict)`. Same shape as `Let` but the first
    // argument is a `Pattern` instead of a bare `Ident`.
    // v0.6 Sec. 3.1: `LET MUT` only accepts a simple identifier,
    // so `LetPattern` always has `mut_ = false`.
    LetPattern {
        pattern: Box<Pattern>,
        #[serde(default)]
        mut_: bool,
        type_annotation: Option<TypeAnnotation>,
        value: Box<Expr>,
        span: Span,
    },
    // Sec. 7.1 IF
    If {
        cond: Box<Expr>,
        then_branch: Box<Expr>,
        else_branch: Option<Box<Expr>>,
        span: Span,
    },
    // Sec. 7.2 WHILE
    While {
        cond: Box<Expr>,
        body: Box<Expr>,
        span: Span,
    },
    // Sec. 7.3 FOR
    For {
        var: String,
        iter: Box<Expr>,
        body: Box<Expr>,
        span: Span,
    },
    // Sec. 7.4 RETURN
    Return {
        value: Option<Box<Expr>>,
        span: Span,
    },
    Break {
        span: Span,
    },
    Continue {
        span: Span,
    },
    // Sec. 8.2 FUN literal (v0.3 Sec. 2.4: optional return annotation;
    // P3-011 adds optional `name` for the named form `FUN(name(params), body)`)
    Fun {
        /// Optional function name (`FUN(name(params), body)`). `None` for
        /// the anonymous form `FUN((params), body)`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        params: Vec<FunParam>,
        return_type: Option<TypeAnnotation>,
        body: Box<Expr>,
        span: Span,
    },
    // Sec. 12.2 OK(value)
    Ok {
        value: Box<Expr>,
        span: Span,
    },
    // Sec. 12.2 ERR(value)
    Err {
        value: Box<Expr>,
        span: Span,
    },
    // Sec. 12.4 PANIC
    Panic {
        value: Box<Expr>,
        span: Span,
    },
    // Sec. 12.3 TRY
    Try {
        value: Box<Expr>,
        span: Span,
    },
    IsOk {
        value: Box<Expr>,
        span: Span,
    },
    IsErr {
        value: Box<Expr>,
        span: Span,
    },
    OrDie {
        value: Box<Expr>,
        default: Box<Expr>,
        span: Span,
    },
    // v0.4 Sec. 7.6: MATCH(value, clauses, default?). First
    // pattern in clauses that matches value wins; its body
    // is evaluated in a fresh scope holding the pattern bindings.
    // The default field is always present; the parser materializes
    // a NULL literal when the source omits the trailing default arm
    // (spec 7.6: may be omitted, defaults to NULL).
    Match {
        value: Box<Expr>,
        clauses: Vec<MatchClause>,
        default: Box<Expr>,
        /// v0.10 Step 8:spec §7.6 允许省略 default 臂,省略时 parser
        /// 物化一个 `NULL` 字面量。静态层必须能分辨「作者写了 default」
        /// 与「default 被省略了」—— 后者才是「漏了分支会静默得到 NULL」
        /// 那个真陷阱。求值语义两边一致(省略 == `NULL`),所以这只是
        /// **记录事实**,不改变任何运行期行为。
        ///
        /// 序列化时 `false`(= 显式写了 default,绝大多数情况)直接省略,
        /// 以免动到 `stable.rs` 里按 serde 形式算的内容哈希。
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        default_synthetic: bool,
        span: Span,
    },
    Import {
        path: String,
        names: Vec<ImportName>,
        span: Span,
    },
    Export {
        names: Vec<ImportName>,
        span: Span,
    },
    /// `SEALED([...])` —— v0.10 Step 6 (build plan §4.2 C2, 决策 D-3)。
    ///
    /// 声明本模块的**公开面**并把它封起来:列出的名字就是全部公开名字。
    /// 与 `EXPORT` 一样走**前缀调用 / 模块头声明**形式
    /// (`SEALED(["add", "mul"])`),因此:
    ///
    /// - `SEALED` **不进入** spec §1.4 关键字表(spec v0.9 §12 保留形式
    ///   继续留空)—— 词法面零扩张;
    /// - 名字列表沿用 `IMPORT` / `EXPORT` 的 `parse_import_name_list`
    ///   文法(字符串 / 裸标识符 / `"原名": "别名"`)。
    ///
    /// 运行期是 no-op(与 `EXPORT` 同款):模块对象本来就只装导出名,
    /// 密封不改变求值语义;契约比对发生在编译期静态层。
    Sealed {
        names: Vec<ImportName>,
        span: Span,
    },
}

impl Expr {
    pub fn span(&self) -> &Span {
        match self {
            Expr::Literal(_, s) => s,
            Expr::Var(_, s) => s,
            Expr::Call { span, .. } => span,
            Expr::Block { span, .. } => span,
            Expr::Array { span, .. } => span,
            Expr::Dict { span, .. } => span,
            Expr::Let { span, .. } => span,
            Expr::LetPattern { span, .. } => span,
            Expr::If { span, .. } => span,
            Expr::While { span, .. } => span,
            Expr::For { span, .. } => span,
            Expr::Return { span, .. } => span,
            Expr::Break { span, .. } => span,
            Expr::Continue { span, .. } => span,
            Expr::Fun { span, .. } => span,
            Expr::Ok { span, .. } => span,
            Expr::Err { span, .. } => span,
            Expr::Panic { span, .. } => span,
            Expr::Try { span, .. } => span,
            Expr::IsOk { span, .. } => span,
            Expr::IsErr { span, .. } => span,
            Expr::OrDie { span, .. } => span,
            Expr::Match { span, .. } => span,
            Expr::Import { span, .. } => span,
            Expr::Export { span, .. } => span,
            Expr::Sealed { span, .. } => span,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_dummy() {
        let s = Span::dummy();
        assert_eq!(s.line_start, 0);
    }

    #[test]
    fn expr_span() {
        let e = Expr::Literal(Literal::Integer(1), Span::new("t.wll", 1, 1));
        assert_eq!(e.span().line_start, 1);
    }

    #[test]
    fn import_name_local_default() {
        let n = ImportName {
            name: "add".into(),
            alias: None,
            span: Span::dummy(),
        };
        assert_eq!(n.local_name(), "add");
        let n = ImportName {
            name: "add".into(),
            alias: Some("math_add".into()),
            span: Span::dummy(),
        };
        assert_eq!(n.local_name(), "math_add");
    }
}
