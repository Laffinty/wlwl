//! 编译期静态 pass(ADR-0020 A3 · build plan Step 2)。
//!
//! # 定位
//!
//! 把 `wlwl check` 从「只 parse」升级为「parse → 可选静态 check」。
//! 本 pass 只做**边界契约检查**,范围限缩为 ADR-0020 Decision 2:
//! **不是**全程序推断,**不是** HM,**不做**流敏感类型收窄。
//!
//! # 三条硬纪律
//!
//! 1. **不误报优先**。任何推导不出确切类型的位置一律落
//!    [`Ty::Dynamic`],而 `Dynamic` 与任何类型可赋值,所以「不确定」永远
//!    不产生诊断。A3 的验收项是「未标注程序在开启模式下不误报」。
//! 2. **不碰内建返回类型**。注册表结构化签名归 A6′(Step 5),在此之前
//!    内建调用一律返回 `Dynamic` —— 所以 A3 只能抓到**用户定义的、带注解
//!    的**函数边界,抓不到内建。这是范围裁剪,不是缺陷。
//! 3. **不报未定义名字**。未定义名字是**运行期 `E0020`**(规范 §11.2 码表
//!    「名字错误」),静态 pass 重复报会让一个问题出两张诊断。
//!    ⚠ [SR-038 同族 · 2026-12-06] 原注写「那由 parser 的 `lint` pass 负责
//!    (`W0001`)」—— 与实现不符:`wlwl_parser::lint` 只发 `W0010` / `W0011` /
//!    `W0012`,`W0001` 是 `wlwl-cli` 的**清单体检**码(位置 `0:0`)。
//!
//! # 与运行时 `E0033` 的关系
//!
//! 两者正交、并存:本 pass 编译期拦,`strict_types` 运行时兜底。本 pass
//! **不修改** `wlwl-eval` 的任何代码,`E0033` 的触发路径与语义完全不变
//! (ADR-0020 S3)。

use std::collections::{HashMap, HashSet};

use wlwl_ast::{Expr, FunParam, Literal, Pattern, Span, StrPart};

use crate::diag::{TypeDiag, TypeDiagKind};
use crate::env::TypeEnv;
use crate::matchx;
use crate::ty::Ty;

/// 对一棵已解析的 AST 跑静态 pass,返回全部诊断(按发现顺序)。
///
/// 调用方在 `gradual_typing = "off"` 时**不应调用本函数**(那才是
/// 「零开销」的保证);`off` 档必须整条静态链路都不执行。
pub fn check_program(expr: &Expr) -> Vec<TypeDiag> {
    check_program_with_builtins(expr, &HashMap::new())
}

/// 同 [`check_program`],但带一张**内建签名表**(Step 5 · A6′)。
///
/// 这条入口存在的理由是**分层**:内建签名住在 `wlwl-eval` 的注册表里,
/// 而 ADR-0020 Decision 1 规定 `wlwl-eval` **不依赖** `wlwl-types`、
/// 反之亦然。所以映射由同时依赖两者的 `wlwl-cli` 那一层完成,本 crate
/// 只接受**已经转成 `Ty` 的**表。
///
/// 首批(A6′)未结构化的 50 条**不在表里** —— 它们等价于「查不到签名」,
/// 静态层落 `Dynamic`、**不产生诊断**。
pub fn check_program_with_builtins(expr: &Expr, builtins: &HashMap<String, Ty>) -> Vec<TypeDiag> {
    check_program_detailed(expr, builtins).diags
}

/// 一个**根作用域**绑定的静态类型 —— 模块契约检查(Step 6)的输入。
///
/// 只收根作用域(`TypeEnv::depth() == 1`),也就是模块顶层能看到的那些
/// 名字:函数体内的局部变量、模式匹配的子句绑定一律不进。理由是模块
/// 契约只对**公开面**说话,而公开面只能是顶层绑定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredBinding {
    /// 绑定名
    pub name: String,
    /// 静态类型:有注解取注解,无注解取推断结果(常常是 `Dynamic`)
    pub ty: Ty,
    /// 定位:有类型注解时指向注解,否则指向绑定表达式
    pub span: Span,
}

/// [`check_program_detailed`] 的产物。
#[derive(Debug, Clone, Default)]
pub struct CheckOutput {
    /// 全部类型诊断(按发现顺序)
    pub diags: Vec<TypeDiag>,
    /// 根作用域绑定的静态类型,同名取最后一次绑定(与重绑定语义一致)
    pub declared: Vec<DeclaredBinding>,
}

/// [`check_program`] 的完整版:除了诊断,还交出根作用域的绑定类型。
///
/// Step 6 的模块契约检查需要后者 —— `E0115`(签名类型 vs 实现注解)要比的
/// 就是这份表。把它做成同一次遍历的副产品而不是另写一遍顶层扫描,是为了
/// 让「推断出来的类型」只有**一个**来源:两处各自推断必然漂移。
pub fn check_program_detailed(expr: &Expr, builtins: &HashMap<String, Ty>) -> CheckOutput {
    check_program_with_options(
        expr,
        &CheckOptions {
            builtins,
            // Step 8 之前 MATCH 检查不存在,所以历史调用方式等价于「开着」。
            match_exhaustiveness: true,
            // [v0.10.1 / R10-023] 这个历史入口不涉及跨模块调用,给空表
            // —— 行为与 v0.10 一致。要接上导入签名走
            // `check_program_with_options` 并显式给 `imported`。
            imported: default_imported(),
        },
    )
}

/// 一次静态遍历的开关(Step 8 起静态层有**两个**子系统,各管各的档位)。
#[derive(Debug, Clone, Copy)]
pub struct CheckOptions<'a> {
    /// 内建签名表(Step 5 · A6′)。空表 = 内建返回类型不可知 → 落
    /// `Dynamic`,不产生诊断。
    pub builtins: &'a HashMap<String, Ty>,
    /// Step 8:是否跑 MATCH 穷尽性 / 可达性检查。`false` = **完全不跑**
    /// —— 这是「零开销」在 MATCH 侧的落点。
    pub match_exhaustiveness: bool,
    /// [v0.10.1 / R10-023] 直接 `IMPORT` 进来的名字 → 签名里声明的类型。
    ///
    /// 空表 = 跨模块调用不参与类型检查(v0.10 的行为)。由
    /// [`crate::imported_sig_types`] 从入口文件的直接依赖签名算出。
    pub imported: &'a std::collections::BTreeMap<String, Ty>,
}

/// `CheckOptions` 的默认:无内建、无导入、跑 MATCH。
fn default_imported() -> &'static std::collections::BTreeMap<String, Ty> {
    static EMPTY: std::sync::OnceLock<std::collections::BTreeMap<String, Ty>> =
        std::sync::OnceLock::new();
    EMPTY.get_or_init(Default::default)
}

/// [`check_program_detailed`] 的开关版。
pub fn check_program_with_options(expr: &Expr, opts: &CheckOptions<'_>) -> CheckOutput {
    let mut checker = Checker::new(opts.builtins);
    checker.imported = opts.imported;
    checker.match_exhaustiveness = opts.match_exhaustiveness;
    checker.check_expr(expr, None);
    CheckOutput {
        diags: checker.diags,
        declared: dedupe_last_binding(checker.declared),
    }
}

/// 同名绑定取最后一次:模块顶层 `LET(f, ...)` 覆盖前者,与 §3.2 重绑定
/// 语义一致,也与 [`TypeEnv`] 的 `bind` 覆盖行为一致。顺序保持首次出现
/// 的位置,便于诊断输出稳定。
fn dedupe_last_binding(bindings: Vec<DeclaredBinding>) -> Vec<DeclaredBinding> {
    let mut out: Vec<DeclaredBinding> = Vec::with_capacity(bindings.len());
    for b in bindings {
        match out.iter_mut().find(|p| p.name == b.name) {
            Some(prev) => *prev = b,
            None => out.push(b),
        }
    }
    out
}

struct Checker<'a> {
    env: TypeEnv,
    diags: Vec<TypeDiag>,
    /// 当前函数的返回值注解栈。最内层生效 —— 嵌套函数的 `RETURN` 不会
    /// 被外层函数的注解误伤。
    returns: Vec<Ty>,
    /// 内建签名表(Step 5 · A6′)。查不到 = 没有签名。
    builtins: &'a HashMap<String, Ty>,
    /// [v0.10.1 / R10-023] 直接导入的名字 → 签名声明的类型。见
    /// [`CheckOptions::imported`]。
    imported: &'a std::collections::BTreeMap<String, Ty>,
    /// 根作用域绑定(Step 6)。见 [`DeclaredBinding`]。
    declared: Vec<DeclaredBinding>,
    /// Step 8:是否跑 MATCH 检查。关掉时那条 pass **完全不执行**。
    match_exhaustiveness: bool,
    /// Step 9:本次调用积累的类型变量绑定(形参 → 实参),用于把返回类型
    /// 里的变量代入。**每次调用前清空** —— 绑定只在一个调用的实参之间成立。
    pending_substitutions: Vec<(String, Ty)>,
    /// [REVIEW P0-2]具名函数的**元数形状**(`必填, 至多`),按函数名索引。
    ///
    /// `Ty::Fun` 只带 `Vec<Ty>`,装不下「哪些形参有默认值 / 末位是不是
    /// `*rest`」—— 那两个信息只存在于 AST 的 `FunParam` 上。运行期按它们
    /// 决定实参个数是否合法(`wlwl-eval` 的调用分派:必填 = 非 rest 且无
    /// default;有 rest 则不限上界),静态层此前没同步,于是
    /// `FUN((name = "hi"), …)` 零参调用、`FUN((a, *rest), …)` 少参调用
    /// 都被误报 `E0111`。
    ///
    /// 单独一张表而不改 `Ty::Fun`:`Ty` 还要渲染进 `.wll.sig` 与
    /// `wlwl schema` 的 JSON,往里塞 arity 会污染那两个对外契约。
    arity: HashMap<String, (usize, usize)>,
}

impl<'a> Checker<'a> {
    fn new(builtins: &'a HashMap<String, Ty>) -> Checker<'a> {
        Checker {
            env: TypeEnv::new(),
            diags: Vec::new(),
            returns: Vec::new(),
            builtins,
            imported: default_imported(),
            declared: Vec::new(),
            // 由 `check_program_with_options` 覆写;默认值等于「关」——
            // 构造器本身不该顺手把一条新 pass 打开。
            match_exhaustiveness: false,
            pending_substitutions: Vec::new(),
            arity: HashMap::new(),
        }
    }

    /// 记录一个根作用域绑定。非根作用域静默忽略 —— 契约只管公开面。
    fn record(&mut self, name: &str, ty: Ty, span: Span) {
        if self.env.depth() == 1 {
            self.declared.push(DeclaredBinding {
                name: name.to_string(),
                ty,
                span,
            });
        }
    }

    fn report(&mut self, kind: TypeDiagKind, span: &Span) {
        self.diags.push(TypeDiag::new(kind, span.clone()));
    }

    /// 「实际类型 vs 期望类型」的统一判定。`Dynamic` 在任一侧都不报 ——
    /// 这是「不误报优先」纪律的落点。
    ///
    /// 判定走 [`Ty::satisfies_annotation`] 而非 `is_assignable_to`:前者
    /// 额外承认 `OPTION[T]` 注解糖的运行时见证(A4)。
    fn require(
        &mut self,
        expected: &Ty,
        found: &Ty,
        kind_of: impl Fn(Ty, Ty) -> TypeDiagKind,
        span: &Span,
    ) -> bool {
        if !found.satisfies_annotation(expected) {
            self.report(kind_of(expected.clone(), found.clone()), span);
            return false;
        }
        true
    }

    /// 遍历并检查一个表达式,返回它推导出的类型。
    ///
    /// `expected` 是**期望类型向下传播**的入口参数:从这里传下去的字面量
    /// 会按期望定型(如 `INTEGER` 字面量喂给 `FLOAT` 形参直接定为
    /// `FLOAT`)。传播的完整规则归 A2′(Step 4),A3 只做字面量一级。
    fn check_expr(&mut self, expr: &Expr, expected: Option<&Ty>) -> Ty {
        match expr {
            Expr::Literal(lit, _) => self.check_literal(lit, expected),

            Expr::Var(name, _) => self.env.lookup(name).cloned().unwrap_or(Ty::Dynamic),
            Expr::Call { name, args, span } => self.check_call(name, args, span),
            Expr::Block { exprs, .. } => {
                let mut last = Ty::Dynamic;
                for (i, e) in exprs.iter().enumerate() {
                    let is_last = i + 1 == exprs.len();
                    let t = if is_last {
                        self.check_expr(e, expected)
                    } else {
                        self.check_expr(e, None)
                    };
                    if is_last {
                        last = t;
                    }
                }
                last
            }
            // A2′:把**期望元素类型**向下推进容器字面量的每个元素,并逐个校验。
            //
            // 无期望类型时退回 Step 2 的「统一」推断(全同才保留,含 Dynamic
            // 或不一致即 Dynamic)。有期望类型时**逐元素报**,而不是等整体失配
            // —— `LET(x: ARRAY[INTEGER], [1, "a"])` 应当指出是 `"a"` 那一项,
            // 整体比对只能给一个笼统的 `ARRAY[INTEGER]` vs `ARRAY[DYNAMIC]`。
            //
            // 校验通过后直接返回**声明的元素类型**:既让整体检查自动通过
            // (元素级诊断已经覆盖了整体失配,避免同一问题报两次),又让推断
            // 结果比 `Dynamic` 更精确 —— 这正是 A2′ 的主要收益。
            Expr::Array { items, .. } => {
                let elem_expected = match expected {
                    Some(Ty::Array(t)) => Some(t.as_ref()),
                    _ => None,
                };
                let mut unified: Option<Ty> = None;
                for item in items {
                    let t = self.check_expr(item, elem_expected);
                    if let Some(want) = elem_expected {
                        self.require(
                            want,
                            &t,
                            |expected, found| TypeDiagKind::AnnotationMismatch { expected, found },
                            &expr_span(item),
                        );
                    }
                    unified = Some(match unified {
                        None => t,
                        Some(prev) => Ty::lub(&prev, &t),
                    });
                }
                Ty::Array(Box::new(
                    elem_expected.map_or_else(|| unified.unwrap_or(Ty::Dynamic), |e| e.clone()),
                ))
            }
            // A2′:**值**侧收到期望值类型并逐条校验。**键**侧不下推期望类型,
            // 但键类型仍按字面量原样推断后参与整体比较 ——
            // 下推会让字面量被错误地按期望定型,而完全不检查又会漏掉
            // 「键声明 STRING 却是整数」这类真实失配。折中做法:
            // 键不接收期望(保持 `1` 就是 INTEGER),但**返回推断出的键类型**,
            // 让外层的整体比较照常把关。
            Expr::Dict { entries, .. } => {
                let val_expected = match expected {
                    Some(Ty::Dict(_, v)) => Some(v.as_ref()),
                    _ => None,
                };
                let mut keys: Option<Ty> = None;
                let mut vals: Option<Ty> = None;
                for (k, v) in entries {
                    let kt = self.check_expr(k, None);
                    let vt = self.check_expr(v, val_expected);
                    if let Some(want) = val_expected {
                        self.require(
                            want,
                            &vt,
                            |expected, found| TypeDiagKind::AnnotationMismatch { expected, found },
                            &expr_span(v),
                        );
                    }
                    keys = Some(match keys {
                        None => kt,
                        Some(prev) => Ty::lub(&prev, &kt),
                    });
                    vals = Some(match vals {
                        None => vt,
                        Some(prev) => Ty::lub(&prev, &vt),
                    });
                }
                Ty::Dict(
                    Box::new(keys.unwrap_or(Ty::Dynamic)),
                    Box::new(
                        val_expected.map_or_else(|| vals.unwrap_or(Ty::Dynamic), |v| v.clone()),
                    ),
                )
            }

            Expr::Let {
                name,
                type_annotation,
                value,
                span,
                ..
            } => {
                let declared = type_annotation
                    .as_ref()
                    .map(|a| Ty::from_type_expr(&a.expr));
                let actual = self.check_expr(value, declared.as_ref());
                // [v0.10.1 / R10-086] 注解**不符**时,绑定必须取**实际**类型。
                //
                // 旧写法 `declared.unwrap_or(actual)` 无条件按注解绑定,于是
                // `LET(max: INTEGER, FUN((a: INTEGER, b: INTEGER) : INTEGER, …))`
                // 报完 E0110 之后,`max` 在作用域里是 INTEGER —— 一个**谎言**。
                // 后面 `max("a", "b")` 的调用检查拿 INTEGER 当被调方,当然
                // 发不出 E0111:实测该文件只报一条 E0110,两处错实参调用
                // 全部沉默。
                //
                // 一个绑定该记的是**这个值实际是什么**。注解不符时如实记
                // 实际类型,下游每一次使用才对得上真相。符不改 —— 保持原样。
                let mut bound = declared.clone().unwrap_or_else(|| actual.clone());
                if let Some(d) = &declared {
                    let at = type_annotation.as_ref().map(|a| &a.span).unwrap_or(span);
                    let ok = self.require(
                        d,
                        &actual,
                        |expected, found| TypeDiagKind::AnnotationMismatch { expected, found },
                        at,
                    );
                    if !ok {
                        bound = actual.clone();
                    }
                }
                // [REVIEW P0-2] 形参表的元数形状挂在**绑定名**上,不是
                // `FUN` 自己的可选 name —— 绝大多数函数是匿名的
                // (`LET(f, FUN(…))`),名字来自这里的 `LET`。挂在 `FUN`
                // 的 name 上会一条都记不上,arity 查表恒空。
                if let Expr::Fun { params, .. } = value.as_ref() {
                    self.arity.insert(name.clone(), arity_shape(params));
                }
                self.env.bind(name.clone(), bound.clone());
                self.record(
                    name,
                    bound.clone(),
                    type_annotation
                        .as_ref()
                        .map(|a| a.span.clone())
                        .unwrap_or_else(|| span.clone()),
                );
                bound
            }
            Expr::LetPattern {
                pattern,
                type_annotation,
                value,
                ..
            } => {
                let declared = type_annotation
                    .as_ref()
                    .map(|a| Ty::from_type_expr(&a.expr));
                let actual = self.check_expr(value, declared.as_ref());
                if let Some(d) = &declared {
                    self.require(
                        d,
                        &actual,
                        |expected, found| TypeDiagKind::AnnotationMismatch { expected, found },
                        &actual_span(value),
                    );
                }
                self.bind_pattern(pattern, &actual);
                let _ = declared;
                actual
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                self.check_expr(cond, None);
                let then_ty = self.check_expr(then_branch, expected);
                match else_branch {
                    Some(e) => {
                        let else_ty = self.check_expr(e, expected);
                        // A2′:取最小公共上界,而不是「相同才保留」。
                        // `IF(c, 1, 2.5)` 从此推断为 `FLOAT` 而非 `Dynamic`。
                        Ty::lub(&then_ty, &else_ty)
                    }
                    None => Ty::Dynamic,
                }
            }
            Expr::While { cond, body, .. } => {
                self.check_expr(cond, None);
                self.check_expr(body, None);
                Ty::Dynamic
            }
            Expr::For {
                var, iter, body, ..
            } => {
                self.check_expr(iter, None);
                self.env.push_scope();
                // FOR 变量的元素类型要等「可迭代协议」落地才推得出来,
                // A3 一律 Dynamic。
                self.env.bind(var.clone(), Ty::Dynamic);
                self.check_expr(body, None);
                self.env.pop_scope();
                Ty::Dynamic
            }
            Expr::Return { value, .. } => {
                let declared = self.returns.last().cloned();
                if let Some(v) = value {
                    let span = expr_span(expr);
                    let actual = self.check_expr(v, declared.as_ref());
                    if let Some(d) = &declared {
                        self.require(
                            d,
                            &actual,
                            |expected, found| TypeDiagKind::ReturnMismatch { expected, found },
                            &span,
                        );
                    }
                }
                Ty::Dynamic
            }
            Expr::Break { .. } | Expr::Continue { .. } => Ty::Dynamic,
            Expr::Fun {
                name,
                params,
                return_type,
                body,
                ..
            } => {
                let param_tys: Vec<Ty> = params.iter().map(param_type).collect();
                let declared_ret = return_type.as_ref().map(|a| Ty::from_type_expr(&a.expr));
                let fun_ty = Ty::Fun {
                    params: param_tys.clone(),
                    ret: Box::new(declared_ret.clone().unwrap_or(Ty::Dynamic)),
                };
                // 具名函数先把签名绑进**外层**作用域,函数体里才能自递归。
                if let Some(n) = name {
                    self.env.bind(n.clone(), fun_ty.clone());
                    self.record(
                        n,
                        fun_ty.clone(),
                        return_type
                            .as_ref()
                            .map(|a| a.span.clone())
                            .unwrap_or_else(|| expr_span(expr)),
                    );
                }
                self.env.push_scope();
                for (p, t) in params.iter().zip(param_tys) {
                    self.env.bind(p.name.clone(), t);
                }
                // 无返回注解时压入 Dynamic:`RETURN` 自然不会报。
                self.returns
                    .push(declared_ret.clone().unwrap_or(Ty::Dynamic));
                let body_ty = self.check_expr(body, declared_ret.as_ref());
                // 块的**尾表达式**就是返回值(spec v0.9 §4.4:括号序列的值
                // 即最后一个表达式的值),只查显式 `RETURN` 会漏掉
                // `FUN((a): STRING, 42)` 这种最常见的写法。
                if let Some(d) = &declared_ret {
                    let span = match body.as_ref() {
                        Expr::Block { span, .. } => span.clone(),
                        other => expr_span(other),
                    };
                    self.require(
                        d,
                        &body_ty,
                        |expected, found| TypeDiagKind::ReturnMismatch { expected, found },
                        &span,
                    );
                }
                self.returns.pop();
                self.env.pop_scope();
                fun_ty
            }
            Expr::Ok { value, .. } => {
                let t = self.check_expr(value, None);
                Ty::Result(Box::new(t), Box::new(Ty::Dynamic))
            }
            Expr::Err { value, .. } => {
                let t = self.check_expr(value, None);
                Ty::Result(Box::new(Ty::Dynamic), Box::new(t))
            }
            Expr::Panic { value, .. } => {
                self.check_expr(value, None);
                Ty::Dynamic
            }
            // `TRY(x)`(spec §8.3):`OK(v)` 时取 `v`,`ERR` 时等价于
            // `RETURN(err)`。所以静态类型就是**成功侧载荷**。
            // 错误侧具体化时(`RESULT[T, STRING]`)不给结论 —— `OK`/`ERR`
            // 是运行期分支,判断哪一支属于类型收窄(A5,已推迟)。
            Expr::Try { value, .. } => {
                let inner = self.check_expr(value, None);
                inner.unwrap_result().cloned().unwrap_or(Ty::Dynamic)
            }
            Expr::IsOk { value, .. } | Expr::IsErr { value, .. } => {
                self.check_expr(value, None);
                Ty::Boolean
            }
            Expr::OrDie { value, default, .. } => {
                let inner = self.check_expr(value, None);
                self.check_expr(default, None);
                // 同样只在错误侧未知时解包。
                inner.unwrap_result().cloned().unwrap_or(Ty::Dynamic)
            }
            Expr::Match {
                value,
                clauses,
                default,
                default_synthetic,
                ..
            } => {
                let scrutinee = self.check_expr(value, None);
                let mut unified: Option<Ty> = None;
                for clause in clauses {
                    // 每个子句的模式绑定在自己的作用域里(spec §7.6)。
                    self.env.push_scope();
                    self.bind_pattern(&clause.pattern, &scrutinee);
                    let t = self.check_expr(&clause.body, expected);
                    self.env.pop_scope();
                    unified = Some(match unified {
                        None => t,
                        Some(prev) => Ty::lub(&prev, &t),
                    });
                }
                let d = self.check_expr(default, expected);
                // A2′:所有子句体与 default 一起取 lub。default 参与合流是
                // 因为它在无子句命中时就是结果值,漏掉它会让「只有 default
                // 有类型」的情形退化成 Dynamic。
                let unified = Ty::lub(&unified.unwrap_or(Ty::Dynamic), &d);
                // [v0.10 Step 8 / P1-1] 穷尽性 / 不可达子句。类型已经推完,
                // 所以这一步不碰类型环境,纯只读判定。开关关着时**不调用**
                // —— 与 `gradual_typing = "off"` 同一套「不跑就是零开销」。
                if self.match_exhaustiveness {
                    let spans: Vec<Span> = clauses.iter().map(|c| c.span.clone()).collect();
                    self.diags.extend(matchx::to_diags(
                        &matchx::check_match(&scrutinee, clauses, *default_synthetic),
                        &expr_span(expr),
                        &spans,
                    ));
                }
                unified
            }
            // IMPORT / EXPORT / SEALED 的**类型**契约归 C1/C2(Step 6 的
            // 模块签名与密封面),但它们的名字面契约不需要类型:
            // 导出集与声明集的差集是纯名字比较,走 [`crate::sig`]。
            // 这里一律落 `Dynamic`,不预判。
            // [v0.10.1 / R10-023] `IMPORT` 把名字连同**签名里声明的类型**
            // 绑进当前作用域。
            //
            // 修之前这一臂直接返回 `Ty::Dynamic`,导入的名字**不参与任何
            // 类型检查**:`math.wll.sig` 写着
            // `EXPORT add (INTEGER, INTEGER) : INTEGER`,消费方的
            // `add("a", "b")` 零诊断。签名的类型只被解析、被展示,从不
            // 被消费。
            //
            // 绑进 `env` 而不是塞进 `builtins`,是为了让 `check_call` 走
            // 「局部作用域优先」那条路的**完整**参数检查 —— `builtins` 那一
            // 路的 `params` 通常是空的(只给返回类型),那样形参根本不比对。
            //
            // 签名里没声明的名字不绑(那是 `E0113` 的地盘,`check_imports`
            // 报);`Dynamic` 绑上去也不误报(`satisfies_annotation` 对
            // Dynamic 恒真)。
            Expr::Import { names, .. } => {
                for n in names {
                    if let Some(ty) = self.imported.get(&n.name) {
                        self.env.bind(n.name.clone(), ty.clone());
                    }
                }
                Ty::Dynamic
            }
            Expr::Export { .. } | Expr::Sealed { .. } => Ty::Dynamic,
        }
    }

    fn check_literal(&mut self, lit: &Literal, expected: Option<&Ty>) -> Ty {
        match lit {
            // 期望类型向下传播的字面量一级:INTEGER 字面量喂 FLOAT 时
            // 直接定为 FLOAT,避免「1 传给 (f: FLOAT)」被误判为收窄。
            Literal::Integer(_) => match expected {
                Some(Ty::Float) => Ty::Float,
                _ => Ty::Integer,
            },
            Literal::Float(_) => Ty::Float,
            Literal::String(_) => Ty::String,
            Literal::Boolean(_) => Ty::Boolean,
            Literal::Null => Ty::Null,
            Literal::Interpolated(parts) => {
                // `${...}` 内是完整表达式,必须继续遍历 —— 插值里藏一个
                // 注解失配不能被漏掉。
                for part in parts {
                    if let StrPart::Expr(inner) = part {
                        self.check_expr(inner.as_ref(), Some(&Ty::String));
                    }
                }
                Ty::String
            }
        }
    }

    fn check_call(&mut self, name: &str, args: &[Expr], span: &Span) -> Ty {
        // `RESULT` 解包族(spec §8.3 消费者注册表)。`IS_OK` / `IS_ERR` /
        // `OR_DIE` / `TRY` 是 **lexer 关键字**,由 parser 降级成 `Expr::*`,已在
        // 上面按节点处理;只有 `UNWRAP` / `UNWRAP_OR` / `ERR_PAYLOAD`
        // 走通用 `Expr::Call` 路径(参见
        // `wlwl-eval/src/lib.rs:5459-5467` 的同名注记),所以必须在
        // 这里特判 —— 否则它们的返回类型永远是
        // `Dynamic`,`RESULT` 的注解糖语义就丢了。
        //
        // 这些是**全局内建**,签名不在类型环境里,故实参没有期望类型可下推。
        if matches!(name, "UNWRAP" | "UNWRAP_OR" | "ERR_PAYLOAD") {
            let arg_tys: Vec<Ty> = args.iter().map(|a| self.check_expr(a, None)).collect();
            return match (name, arg_tys.len()) {
                ("UNWRAP", 1) | ("UNWRAP_OR", 2) => unwrap_side(&arg_tys[0], Side::Ok),
                ("ERR_PAYLOAD", 1) => unwrap_side(&arg_tys[0], Side::Err),
                // 元数不对:交回运行时报(它的 arity 诊断更准,
                // 且不在 A4 范围)。
                _ => Ty::Dynamic,
            };
        }

        // [v0.12.0 / R-4] `IS_OK` / `IS_ERR` / `OR_DIE` **不再是关键字**
        // (规范 §1.4 的关键字表只有 15 个)⇒ 解析器不再把它们降级成
        // `Expr::IsOk` / `Expr::IsErr` / `Expr::OrDie` ⇒ 它们现在走**通用
        // `Expr::Call` 路径** ⇒ 必须在这里特判,否则它们的返回类型永远是
        // `Dynamic`(`IS_OK` 的 `RESULT` 注解糖语义就丢了)。
        //
        // ⚠ `OR_DIE` 是 `UNWRAP_OR` 的**弃用别名** ⇒ 与 `UNWRAP_OR` 同款。
        match name {
            "IS_OK" | "IS_ERR" => {
                for a in args {
                    self.check_expr(a, None);
                }
                return Ty::Boolean;
            }
            "OR_DIE" => {
                let arg_tys: Vec<Ty> = args.iter().map(|a| self.check_expr(a, None)).collect();
                return match arg_tys.len() {
                    2 => unwrap_side(&arg_tys[0], Side::Ok),
                    _ => Ty::Dynamic,
                };
            }
            _ => {}
        }

        // 签名解析:**局部作用域优先**,其次内建签名表(A6′),最后 Dynamic。
        //
        // 遮蔽优先是必须的:spec §3.5 的 `allow_builtin_shadow` 允许用户
        // 重新绑定内建名,此时内建签名**不适用**,否则会对用户的定义报错。
        if let Some(local) = self.env.lookup(name).cloned() {
            let Ty::Fun { params, ret } = local else {
                // 局部绑定不是函数(普通变量被当函数调)——交给运行时报。
                return Ty::Dynamic;
            };
            // [REVIEW P0-2]元数判定用**形参表的真实形状**,不是 `len()`。
            // 查不到形状(理论上只有非函数字面量走到这里)时退回 `len()`,
            // 即修复前的行为。
            let shape = self.arity.get(name).copied();
            return self.check_call_with_sig(args, span, &params, *ret, shape);
        }
        let Some(builtin) = self.builtins.get(name).cloned() else {
            // 既无局部签名也无内建签名(首批未覆盖的 50 条 / 未知名字)。
            return Ty::Dynamic;
        };
        let Ty::Fun { params, ret } = builtin else {
            return Ty::Dynamic;
        };
        // 内建首批只给返回类型,`params` 为空 → 逐位都拿不到期望,
        // 实参各自独立推导,元数也不检查(可选形参与变长实参会让精确
        // 元数必然误报,见 `wlwl-eval::registry::BuiltinSig::params`)。
        self.check_call_with_sig(args, span, &params, *ret, None)
    }

    /// 拿到签名后的共用路径:下推期望类型 → 推导实参 → 比对。
    ///
    /// [REVIEW P0-2]`arity` 是**形参表的真实元数形状**`(必填, 至多)`;
    /// `None` = 不查元数(内建首批的形参未知,查了必误报)。修复前这里是
    /// 一个 `bool`,判定是 `params.len() != args.len()` —— 那对带默认形参
    /// 或 `*rest` 变长尾参的函数是错的,而运行期允许这两种形态。
    fn check_call_with_sig(
        &mut self,
        args: &[Expr],
        span: &Span,
        params: &[Ty],
        ret: Ty,
        arity: Option<(usize, usize)>,
    ) -> Ty {
        // A2′:实参按签名的形参类型**逐位下推**期望类型。必须在推导
        // 实参**之前**拿到签名 —— 字面量与容器字面量只有拿到期望类型才会
        // 按期望定型。元数不足时 `params.get(i)` 给出 `None`,不会越界。
        //
        // [Step 9] 变量绑定是**每次调用独立**的:先清空上一次残留,否则
        // 两次无关的调用会把变量串起来。
        self.pending_substitutions.clear();
        let arg_tys: Vec<Ty> = args
            .iter()
            .enumerate()
            .map(|(i, a)| self.check_expr(a, params.get(i)))
            .collect();

        if let Some((required, max)) = arity {
            if arg_tys.len() < required || arg_tys.len() > max {
                self.report(
                    TypeDiagKind::CallArityMismatch {
                        expected: required,
                        max,
                        found: arg_tys.len(),
                    },
                    span,
                );
                return ret;
            }
        }
        // [v0.10.1 / R10-024] 泛型绑定表建在**形参循环之外**。
        //
        // 旧写法在循环体内每次 `Vec::new()`,于是 `FUN((a: T, b: T))` 的两个
        // `T` 各自独立实例化 —— 同一个变量名在两处出现被当成两个无关的变量。
        // 提到循环外之后,第二次出现会看到第一次的绑定,这才是「同一个变量」。
        let mut bindings: Vec<(String, Ty)> = Vec::new();
        for (position, (expected_t, found_t)) in params.iter().zip(&arg_tys).enumerate() {
            // [v0.10 Step 9 / P1-2] 泛型实例化:声明类型里带类型变量时,
            // 先按实参把变量绑定起来(顺带验约束),再判实参填不填得进。
            //
            // 报出来的 `expected` 是**未代入的**声明类型 —— 这样消息里留着
            // `T: Comparable`,而不是被抹成实参类型。约束不满足时它同样
            // 走这条既有的调用失配路径:**本 Step 不新增错误码**,约束不
            // 满足就是「实参不符合被调方声明的形参类型」。
            if expected_t.vars().is_empty() {
                if !found_t.satisfies_annotation(expected_t) {
                    self.report(
                        TypeDiagKind::CallArgMismatch {
                            position,
                            expected: expected_t.clone(),
                            found: found_t.clone(),
                        },
                        span,
                    );
                }
                continue;
            }
            let ok = crate::ty::instantiate(expected_t, found_t, &mut bindings);
            if !ok {
                self.report(
                    TypeDiagKind::CallArgMismatch {
                        position,
                        expected: expected_t.clone(),
                        found: found_t.clone(),
                    },
                    span,
                );
            }
        }
        // 记下这次调用的全部实例化,返回类型要用它代入。
        self.pending_substitutions.extend(bindings);
        crate::ty::substitute(&ret, &self.pending_substitutions)
    }

    /// 把模式里的名字绑进当前作用域。`ty` 是被匹配值的类型。
    fn bind_pattern(&mut self, pattern: &Pattern, ty: &Ty) {
        match pattern {
            Pattern::Ident(name, span) => {
                self.env.bind(name.clone(), ty.clone());
                self.record(name, ty.clone(), span.clone());
            }
            Pattern::Wildcard(_) | Pattern::Literal(..) => {}
            Pattern::Array(items, rest, _) => {
                let elem = match ty {
                    Ty::Array(e) => (**e).clone(),
                    _ => Ty::Dynamic,
                };
                for item in items {
                    self.bind_pattern(item, &elem);
                }
                if let Some(r) = rest {
                    self.bind_pattern(r, &Ty::Array(Box::new(elem)));
                }
            }
            Pattern::Dict(entries, _) => {
                // spec §2.1:键限 STRING / INTEGER。键是这两种字面量时
                // 值类型可知,否则 Dynamic。
                let value_ty = match ty {
                    Ty::Dict(_, v) => (**v).clone(),
                    _ => Ty::Dynamic,
                };
                for (key_expr, sub) in entries {
                    self.check_expr(key_expr, None);
                    let v = match key_expr {
                        Expr::Literal(Literal::String(_) | Literal::Integer(_), _) => {
                            value_ty.clone()
                        }
                        _ => Ty::Dynamic,
                    };
                    self.bind_pattern(sub, &v);
                }
            }
            Pattern::Constructor { name, inner, .. } => {
                let t = match ty {
                    Ty::Result(ok_t, err_t) => {
                        if name == "OK" {
                            (**ok_t).clone()
                        } else {
                            (**err_t).clone()
                        }
                    }
                    _ => Ty::Dynamic,
                };
                self.bind_pattern(inner, &t);
            }
        }
    }
}

/// 取 `RESULT` 的哪一侧。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// `OK(v)` 的载荷 —— `UNWRAP` / `UNWRAP_OR` / `TRY` / `OR_DIE` 的结果。
    Ok,
    /// `ERR(e)` 的载荷 —— `ERR_PAYLOAD` 的结果。
    Err,
}

/// 解包族的返回类型。
///
/// 只在**另一侧未知**（`Dynamic`）时给出结论:另一侧一旦
/// 具体化,`OK` / `ERR` 就是**运行期分支**,静态层无从知道
/// 实际走了哪一支(属于类型收窄,A5 已推迟)。给不出结论
/// 就回退 `Dynamic` → 不报,符合「不误报优先」。
fn unwrap_side(ty: &Ty, side: Side) -> Ty {
    match ty {
        Ty::Result(ok, err) => {
            let known = ok.is_dynamic() || err.is_dynamic();
            if !known {
                return Ty::Dynamic;
            }
            match side {
                Side::Ok if err.is_dynamic() => (**ok).clone(),
                Side::Err if ok.is_dynamic() => (**err).clone(),
                _ => Ty::Dynamic,
            }
        }
        other if other.is_dynamic() => Ty::Dynamic,
        // 非 `RESULT` 交给运行时报(`E0030`),静态层不重复报。
        _ => Ty::Dynamic,
    }
}

/// 形参的类型:有注解用注解,否则 `Dynamic`(未标注即回退)。
fn param_type(p: &FunParam) -> Ty {
    p.type_annotation
        .as_ref()
        .map_or(Ty::Dynamic, |a| Ty::from_type_expr(&a.expr))
}

/// [REVIEW P0-2]形参表 → `(必填, 至多)`。
///
/// 与运行期的调用分派同一套规则(`wlwl-eval` 里处理形参的那段):末位是
/// `*rest` 则实参个数**不设上界**;有默认值的形参不计入必填。没有可选 /
/// 变长形参时返回 `(len, len)`,与修复前的判定完全等价。
fn arity_shape(params: &[FunParam]) -> (usize, usize) {
    let has_rest = params.last().is_some_and(|p| p.is_rest);
    let required = params
        .iter()
        .filter(|p| !p.is_rest && p.default_expr.is_none())
        .count();
    let max = if has_rest { usize::MAX } else { params.len() };
    (required, max)
}

/// 表达式节点的 span(AST 里每个变体都带一个)。
fn expr_span(e: &Expr) -> Span {
    match e {
        Expr::Literal(_, s)
        | Expr::Var(_, s)
        | Expr::Call { span: s, .. }
        | Expr::Block { span: s, .. }
        | Expr::Array { span: s, .. }
        | Expr::Dict { span: s, .. }
        | Expr::Let { span: s, .. }
        | Expr::LetPattern { span: s, .. }
        | Expr::If { span: s, .. }
        | Expr::While { span: s, .. }
        | Expr::For { span: s, .. }
        | Expr::Return { span: s, .. }
        | Expr::Break { span: s }
        | Expr::Continue { span: s }
        | Expr::Fun { span: s, .. }
        | Expr::Ok { span: s, .. }
        | Expr::Err { span: s, .. }
        | Expr::Panic { span: s, .. }
        | Expr::Try { span: s, .. }
        | Expr::IsOk { span: s, .. }
        | Expr::IsErr { span: s, .. }
        | Expr::OrDie { span: s, .. }
        | Expr::Match { span: s, .. }
        | Expr::Import { span: s, .. }
        | Expr::Export { span: s, .. }
        | Expr::Sealed { span: s, .. } => s.clone(),
    }
}

/// 值表达式的 span(用于 `LET([a,b], v)` 注解失配的定位)。
fn actual_span(e: &Expr) -> Span {
    expr_span(e)
}

// ══ [W-32 / G-2] 静态并发契约检查(两条规则)═════════════════════════
//
// 需求清单 G-2:「`wlwl check` 能静态发现本次实测到的两类错误:
//  1. 宿主挂起点成员出现在**任务体之外**(含嵌套闭包内);
//  2. 跨任务共享可变绑定(§17.0.1 违规)」。
//
// 两条规则的**判定**都在本文件(静态分析层);**呈现**在 `wlwl-cli` 的
// 单一收集函数 `collect_static_diagnostics` 里(`wlwl check` 与 LSP
// 共用同一份 ⇒ 编辑器里的划线不会比命令行少)。
//
// ⚠ **规则侧零改动**:规则 ① 复用**既有**码 `E0014`;规则 ② 走
//   「**规范符合性提示**」形态(**不带 E/W 码**,带稳定名称
//   `shared-mutable-binding`)⇒ 不新增诊断码、不进附录 A、不改退出码表。

/// [W-32 / G-2 规则 ②] 一条**规范符合性提示** —— **不带 E/W 码**。
///
/// 业主 2026-10-27 裁决(计划书 §10 Q4):G-2 规则 ② **进 v1.0.4**,
/// 但 1.0.x **没有新诊断码的通道**(一致性册 §129)⇒ 它只能走
/// 「规范符合性提示」形态:**稳定名称** + 一行消息 + 一个位置。
///
/// ⚠ **这不是诊断码** ⇒ 不得写进任何码表 / 附录 A / 总纲 §0.9。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticNotice {
    /// **稳定名称**(机器可读):`shared-mutable-binding`。
    ///
    /// ⚠ 它**不是** E/W 码 ⇒ 不得被任何「码表完整性」检查当成码。
    pub name: &'static str,
    /// 人类可读的一行消息(渲染必须确定)。
    pub message: String,
    /// 位置。
    pub span: Span,
}

/// [W-32 / G-2] 两条静态并发规则的产物。
#[derive(Debug, Clone, Default)]
pub struct ConcurrencyFindings {
    /// 规则 ①:复用 `E0014` 的诊断(按 (行, 列) 排)。
    pub diags: Vec<TypeDiag>,
    /// 规则 ②:**无 E/W 码**的规范符合性提示(按 (行, 列) 排)。
    pub notices: Vec<StaticNotice>,
}

/// [W-32 / G-2 规则 ①] **宿主挂起点成员**名单。
///
/// ⚠ **逐字取自运行期**(`wlwl-eval` 的 `Evaluator::is_host_suspend_member`)
///   —— 两边**必须一致**:多算一个会把正常程序判死,少算一个会放过违规程序。
///
/// ⚠ **不能把 `std.net` 的整个 `TCP_*` 族算进来**:`TCP_LISTEN` /
///   `TCP_SEND` / `TCP_CLOSE` / `TCP_PEER` / `TCP_LOCAL_ADDR` /
///   `TCP_SET_TIMEOUT` / `TCP_CLOSE_LISTENER` **不等** ⇒ 它们在模块顶层是
///   **正常**写法(监听必须在顶层)⇒ 算进来会把正常程序判死。
///
/// ⚠ `SLEEP_ASYNC` 的**气泡豁免是运行期的**(气泡内它等同 `SLEEP` ⇒
///   立刻返回 ⇒ 不是挂起点)—— 静态层靠 `WalkCtx::in_bubble` 跟着豁免
///   (见 `ConcurrencyAnalyzer::is_outside_task`)。
pub const HOST_SUSPEND_MEMBERS: [&str; 5] = [
    "TCP_ACCEPT",
    "TCP_RECV",
    "SLEEP_ASYNC",
    "HTTP_REQUEST_ASYNC",
    "PROCESS_RUN_ASYNC",
];

/// [W-32 / G-2 规则 ②] 规则 ② 的**稳定名称**。
///
/// ⚠ **不是诊断码** —— 它不进码表、不进附录 A、不进总纲 §0.9;
///   它的作用是让机器(编辑器 / CI)能**按名字**认出这条提示。
pub const SHARED_MUTABLE_BINDING: &str = "shared-mutable-binding";

// ── [SR-044] 并发契约分析的**确定性工作量计数** ────────────────────
//
// 三条硬要求(同 `wlwl-eval/tests/complexity_cost_contract.rs` 的体例):
//
// ① **不用墙钟比值** —— 读数是「函数体被走查了多少次」这种**可复算**的量。
// ② **计量点收在被测结构内部** —— 计量点在**展开发生处**
//    (`ConcurrencyAnalyzer::expand_fn`),不是**调用点**:在调用点计数的话,
//    把内部实现换掉也照样看不见工作量变化。
// ③ **线程局部** —— `cargo test` 的用例**并行**跑,全局计数会被别的用例搅浑。

/// [SR-044] 并发契约分析的**确定性工作量计数**。
///
/// ⚠ **线程局部,不是 `static`**(同 `wlwl_value::ValueWorkCounters` 的体例)
///   —— `cargo test` 的用例**并行**跑,全局计数会被别的用例搅浑 ⇒ 每个用例
///   只看见自己那次运行的工作量。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConcurrencyWorkCounters {
    /// **命名函数的函数体**被走查的次数。
    ///
    /// ⚠ 计量点在**展开发生处**(`ConcurrencyAnalyzer::expand_fn`):一次
    ///   「按名调用 ⇒ 走查那个函数的体」记 1。
    /// ⚠ **递归护栏挡下的那次不算** —— 那次函数体**根本没走查**。
    /// ⚠ 只覆盖**按名展开**这条路径(SR-044 的成本所在);`SPAWN` / `SCOPE` /
    ///   `TEST_BUBBLE` / `TIMEOUT` 的实参体**不在此计数内** —— 那四条路径
    ///   每个调用点至多走查一次,不是本缺陷的成本源。
    pub named_fn_body_walks: u64,
}

thread_local! {
    static CONCURRENCY_WORK: std::cell::Cell<ConcurrencyWorkCounters> =
        std::cell::Cell::new(ConcurrencyWorkCounters::default());
}

/// 读**当前线程**的并发契约分析工作量计数。**只给测试与基准读**。
pub fn concurrency_work_counters() -> ConcurrencyWorkCounters {
    CONCURRENCY_WORK.with(|c| c.get())
}

/// 清零**当前线程**的并发契约分析工作量计数。**只给测试与基准读**。
pub fn reset_concurrency_work_counters() {
    CONCURRENCY_WORK.with(|c| c.set(ConcurrencyWorkCounters::default()));
}

/// 累加一次「命名函数体被走查」—— **计量点**(在展开发生处)。
fn note_named_fn_body_walk() {
    CONCURRENCY_WORK.with(|c| {
        let mut w = c.get();
        w.named_fn_body_walks += 1;
        c.set(w);
    });
}

/// [W-32 / G-2] 两条静态并发规则的**唯一**入口。
///
/// 与类型检查(`check_program_with_options`)**分开**是有意的:这两条是
/// **并发册 §17.0 / §17.0.1** 的契约检查,不受 `gradual_typing` /
/// `match_exhaustiveness` 两个开关门控(那两个开关管的是「类型推断」
/// 这条链路;并发契约与类型无关)。
///
/// ⚠ 代价:调用方必须**无条件**调用它 ——「两个开关都关 ⇒ 整条静态链路
///   都不跑」那条零开销承诺,指的是**不建内建签名表、不跑类型检查**;
///   本函数只做一次 AST 走查(与 `wlwl_parser::lint` 同量级)。
pub fn check_concurrency_contract(expr: &Expr) -> ConcurrencyFindings {
    let mut a = ConcurrencyAnalyzer::new();
    a.run(expr);
    a.finish()
}

/// 走查上下文:「相对任务体帧的嵌套深度」等运行期事实的**静态镜像**。
///
/// ⚠ 这一组字段**逐条对应** `wlwl-eval` 的 `Evaluator::task_body_depth`
///   与 `Evaluator::clock_bubble` —— 静态层与运行期的一致性全靠这里。
#[derive(Clone)]
struct WalkCtx {
    /// 相对**任务体帧**的嵌套深度。
    ///
    /// * `None` —— 不在任何任务体帧内(模块顶层那一层)。运行期那里
    ///   `task_body_depth` 也是 `None` ⇒ `host_suspend_outside_task`
    ///   **不动**(那条由既有的「挂起信号逃到顶层」通路处理)。
    /// * `Some(0)` —— 任务体**自己的顶层语句** ⇒ **合法**。
    /// * `Some(k)`(`k >= 1`) —— 已经**嵌套进更深的闭包** ⇒
    ///   **不在任务体内** ⇒ `E0014`。
    depth: Option<u32>,
    /// 当前是否在**时钟气泡**内。
    ///
    /// ⚠ 气泡内的 `SLEEP_ASYNC` **不是**挂起点成员(运行期豁免)⇒
    ///   静态层必须跟着豁免,否则会把**合法**程序判死。
    in_bubble: bool,
    /// 正在展开的**命名函数**栈(防递归展开)。
    fn_stack: Vec<String>,
}

impl WalkCtx {
    /// 进入一个**普通闭包**体:相对当前深度**深一层**。
    ///
    /// ⚠ `None` **粘住**(`map` 而不是 `map_or`):运行期的
    ///   `enter_nested_closure_frame` 只在 `Some(k)` 时 `k += 1`,
    ///   `None` 保持 `None` ⇒ 模块顶层那一层再怎么嵌闭包都还是
    ///   「不在任何任务体帧内」。
    fn closure_child(&self) -> WalkCtx {
        WalkCtx {
            depth: self.depth.map(|k| k + 1),
            in_bubble: self.in_bubble,
            fn_stack: self.fn_stack.clone(),
        }
    }
}

/// 一个**任务实例**的走查状态(规则 ② 用)。
struct TaskFrame {
    /// 这个任务帧的**唯一编号**。
    ///
    /// ⚠ [SR-044] 记忆化键的**一维**:同一个函数在**不同任务帧**里展开时,
    ///   规则 ② 的记账**落点不同**(各自的任务帧)⇒ 不能共用一次展开 ⇒
    ///   编号必须能把帧**逐个**区分开。
    id: u64,
    /// 这个任务体引用到的**模块顶层 `LET MUT`** 名字。
    refs: std::collections::BTreeSet<String>,
    /// 这个任务体**内部**绑定的名字(遮蔽 ⇒ 不计入)。
    locals: HashSet<String>,
}

/// [SR-044] 一次「按名展开」的**记忆化键**。
///
/// ⚠ 键里的每一维都**必须**在,因为它决定了「这次展开会做什么」:
///
/// * `name` —— 展开的是**哪个**函数体。
/// * `depth` —— 嵌套深度 ⇒ 决定「宿主挂起点成员在任务体之外」(规则 ①)
///   的判定(深度 ≥ 1 ⇒ 报)。
/// * `in_bubble` —— 时钟气泡豁免(规则 ①)。
/// * `fn_stack` —— **递归护栏**判的是「这个名字在不在当前展开栈里」⇒
///   同一个函数在**不同的栈**下护栏结果可能不同(栈里有它 ⇒ 不展开)⇒
///   少了这一维就会把「该展开的那一次」当成「已展开」跳过 ⇒ **漏报**。
/// * `task_frame` —— 规则 ② 的记账落点(见 [`TaskFrame::id`])。
#[derive(Clone, PartialEq, Eq, Hash)]
struct ExpandKey {
    /// 被展开的函数名。
    name: String,
    /// 展开点的嵌套深度(`None` = 不在任何任务体帧内)。
    depth: Option<u32>,
    /// 展开点是否在**时钟气泡**内。
    in_bubble: bool,
    /// 展开点所在的**展开栈**(当前正在展开的命名函数序列)。
    fn_stack: Vec<String>,
    /// 展开点所在的**最内层任务帧**编号(不在任何任务体内 ⇒ 0)。
    task_frame: u64,
}

/// [W-32 / G-2] 两条规则的走查器。
struct ConcurrencyAnalyzer<'a> {
    /// 模块**顶层**的 `LET MUT` 绑定:名字 → 声明处。
    ///
    /// ⚠ 判据只看**模块顶层**这一类 cell(规则 ② 的口径,见函数文档)。
    module_muts: std::collections::BTreeMap<String, Span>,
    /// `IMPORT` 带来的「本地名 → 标准库成员名」(只收 `wlwl:std*` 的导入)。
    ///
    /// ⚠ 用户模块(`IMPORT("./math", …)`)里的同名成员**不是**宿主挂起点
    ///   成员(运行期只有 `Value::NativeFn` 才进那条判据)⇒ 不收。
    std_imports: HashMap<String, String>,
    /// **用户自己**绑定的名字(遮蔽 ⇒ 该调用不是标准库成员)。
    user_bindings: HashSet<String>,
    /// 命名函数 → 它的 `FUN` 表达式。
    fn_defs: HashMap<String, &'a Expr>,
    /// 规则 ① 的诊断(走查顺序;末尾去重 + 排序)。
    diags: Vec<TypeDiag>,
    /// 规则 ②:每个模块顶层 `LET MUT` 被**哪些任务实例**引用。
    cell_tasks: std::collections::BTreeMap<String, std::collections::BTreeSet<(u32, u32)>>,
    /// 当前**任务体**的栈(最内层在最后)。
    tasks: Vec<TaskFrame>,
    /// 任务帧编号的**发号器**(见 [`TaskFrame::id`]);`0` 保留给
    /// 「不在任何任务体内」。
    task_frame_seq: u64,
    /// [SR-044] 已经展开过的组合(见 [`ExpandKey`])。
    ///
    /// ⚠ **每次分析一份**(`ConcurrencyAnalyzer::new()` 里新建)⇒ 不跨
    ///   两次 `check_concurrency_contract` 串味。
    expanded: HashSet<ExpandKey>,
}

impl<'a> ConcurrencyAnalyzer<'a> {
    fn new() -> Self {
        ConcurrencyAnalyzer {
            module_muts: std::collections::BTreeMap::new(),
            std_imports: HashMap::new(),
            user_bindings: HashSet::new(),
            fn_defs: HashMap::new(),
            diags: Vec::new(),
            cell_tasks: std::collections::BTreeMap::new(),
            tasks: Vec::new(),
            task_frame_seq: 0,
            expanded: HashSet::new(),
        }
    }

    /// 走查整棵树。
    fn run(&mut self, root: &'a Expr) {
        // ① 预扫:定义(函数 / 导入 / 顶层 `LET MUT` / 用户绑定名)。
        self.collect_defs(root, true);
        // ② 走查。
        let ctx = WalkCtx {
            depth: None,
            in_bubble: false,
            fn_stack: Vec::new(),
        };
        self.walk(root, &ctx);
    }

    // ── 预扫 ────────────────────────────────────────────────────────

    /// 收集定义。`module_level` = 当前位置是不是**模块顶层**。
    fn collect_defs(&mut self, e: &'a Expr, module_level: bool) {
        match e {
            Expr::Block { exprs, .. } => {
                for x in exprs {
                    self.collect_defs(x, module_level);
                }
            }
            Expr::Let {
                name,
                mut_,
                value,
                span,
                ..
            } => {
                if module_level {
                    self.module_binding(name, *mut_, span.clone());
                }
                self.user_bindings.insert(name.clone());
                if let Expr::Fun { .. } = &**value {
                    self.fn_defs.insert(name.clone(), value);
                }
                self.collect_defs(value, false);
            }
            Expr::LetPattern { pattern, value, .. } => {
                for n in pattern_names(pattern) {
                    self.user_bindings.insert(n);
                }
                self.collect_defs(value, false);
            }
            Expr::Fun {
                name, params, body, ..
            } => {
                if let Some(fname) = name {
                    self.fn_defs.insert(fname.clone(), e);
                }
                for p in params {
                    self.user_bindings.insert(p.name.clone());
                }
                self.collect_defs(body, false);
            }
            Expr::Call { args, .. } => {
                for a in args {
                    self.collect_defs(a, false);
                }
            }
            Expr::Import { path, names, .. } => {
                // ⚠ 只有 `wlwl:std*` 的导入会带进宿主挂起点成员。
                //
                // [SR-047] **空名单不绑定任何名字** —— 与运行期同口径
                // (`Evaluator::eval_import` 只绑 `names` 里那几条;空名单
                // ⇒ 一条都不绑 ⇒ 被引用的名字在运行期是 `E0020` 未定义)。
                //
                // 规范依据:语言核心册 §9.2「`IMPORT(path, ["a", "b"])` 将模块
                // `path` 的导出名 `a`、`b` 绑定到当前作用域」+ 附录 A.2 的
                // `name_array = "[" [ NameItem { "," NameItem } ] "]"` ——
                // **空数组就是空数组**,规范里**没有**「整模块导入」这条形态。
                //
                // ⚠ 此前这里把空名单读成「整模块导入」⇒ 静态层把**五个**
                //   宿主挂起点成员全按「本地名 = 成员名」收下 ⇒ 静态层与运行期
                //   对**同一个坏程序**给出不同的诊断（静态层报 E0014 形状的
                //   并发契约诊断,运行期报 `E0020` 未定义名字)⇒ **误导修法**:
                //   用户会去修并发,而不是修那个没绑定的名字。
                //
                // ⚠ **实测（SR-047 负向验证时的读数）**：这条分支**不只是**
                //   「多认了五个名字」—— 它还会**覆盖**已有导入建立的
                //   「本地名 → 成员名」映射（`std_imports` 是同一张表）⇒
                //   一条**改名**导入（`["SLEEP_ASYNC": "TCP_RECV"]`）会被后面的
                //   空名单导入改写成 `TCP_RECV → TCP_RECV` ⇒ 规则 ① 报出来的
                //   成员名**变成另一个**。这条已修（契约用例
                //   `tests/sr047_048_types_contract.rs` 的
                //   `an_empty_name_list_import_does_not_rewrite_an_existing_binding`）。
                //
                // ⚠ **已收口（裁决）**：静态层对「**没导入**就调用宿主挂起点成员」的
                //   坏程序**不再**报规则 ① —— 那条诊断原先来自
                //   [`ConcurrencyAnalyzer::host_suspend_member`] 里的
                //   `unwrap_or(name)` **兜底**（按**拼写**认成员,不看有没有
                //   导入）⇒ 该兜底已按 §10.1 收紧为「**必须真的导入过**」
                //   （见该函数的文档）⇒ 那个「误导修法」的报法**已消**:
                //   这类程序由运行期报 `E0020`（未定义名字）——那才是它真正的错。
                if path.starts_with("wlwl:std") {
                    for n in names {
                        self.std_imports
                            .insert(n.local_name().to_string(), n.name.clone());
                    }
                }
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                self.collect_defs(cond, false);
                self.collect_defs(then_branch, false);
                if let Some(b) = else_branch {
                    self.collect_defs(b, false);
                }
            }
            Expr::While { cond, body, .. } => {
                self.collect_defs(cond, false);
                self.collect_defs(body, false);
            }
            Expr::For {
                var, iter, body, ..
            } => {
                self.user_bindings.insert(var.clone());
                self.collect_defs(iter, false);
                self.collect_defs(body, false);
            }
            Expr::Return { value: Some(v), .. } => {
                self.collect_defs(v, false);
            }
            Expr::Return { value: None, .. } => {}
            Expr::Ok { value, .. }
            | Expr::Err { value, .. }
            | Expr::Panic { value, .. }
            | Expr::Try { value, .. }
            | Expr::IsOk { value, .. }
            | Expr::IsErr { value, .. } => self.collect_defs(value, false),
            Expr::OrDie { value, default, .. } => {
                self.collect_defs(value, false);
                self.collect_defs(default, false);
            }
            Expr::Array { items, .. } => {
                for x in items {
                    self.collect_defs(x, false);
                }
            }
            Expr::Dict { entries, .. } => {
                for (k, v) in entries {
                    self.collect_defs(k, false);
                    self.collect_defs(v, false);
                }
            }
            Expr::Match {
                value,
                clauses,
                default,
                ..
            } => {
                self.collect_defs(value, false);
                for c in clauses {
                    self.collect_defs(&c.body, false);
                }
                self.collect_defs(default, false);
            }
            _ => {}
        }
    }

    /// 模块顶层的一个绑定 ⇒ 记下它是不是**可变**的。
    ///
    /// ⚠ **同名取最后一次**:模块顶层的重绑定语义与 §3.2 一致(与
    ///   `TypeEnv::bind` 的覆盖行为一致)⇒ 先 `LET MUT(x)` 后 `LET(x)`
    ///   之后,`x` 就**不再**是模块顶层的可变绑定了。
    fn module_binding(&mut self, name: &str, is_mut: bool, span: Span) {
        if is_mut {
            self.module_muts.insert(name.to_string(), span);
        } else {
            self.module_muts.remove(name);
        }
    }

    // ── 走查 ────────────────────────────────────────────────────────

    fn walk(&mut self, e: &'a Expr, ctx: &WalkCtx) {
        match e {
            Expr::Block { exprs, .. } => {
                for x in exprs {
                    self.walk(x, ctx);
                }
            }
            Expr::Let { name, value, .. } => {
                self.bind_local(name);
                self.walk(value, ctx);
            }
            Expr::LetPattern { pattern, value, .. } => {
                for n in pattern_names(pattern) {
                    self.bind_local(&n);
                }
                self.walk(value, ctx);
            }
            Expr::Fun { .. } => {
                // ⚠ **函数体不在定义处走查** —— 它只在**被调用**的地方走查
                //   (`SPAWN` / `SCOPE` / `TEST_BUBBLE` / `TIMEOUT` 的实参,
                //   或按名字调用一个用户函数)。
                //
                //   为什么:闭包体**什么时候跑**取决于谁调它。在定义处走查
                //   会把「运行期根本不执行的那段代码」也报出去 ⇒ **误报**;
                //   最要命的是 `TEST_BUBBLE` 的气泡豁免会被绕过去(定义处
                //   不在气泡里,调用处才在)⇒ 合法程序被判死。
                //
                //   代价:闭包**作为实参**传给别的调用(例如 `MAP(xs, FUN(…))`)
                //   时不分析 ⇒ **漏报**(记在「已知差异」清单里)。
            }
            Expr::Call {
                name, args, span, ..
            } => self.walk_call(name, args, span, ctx),
            Expr::Var(name, _) => self.note_reference(name),
            Expr::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                self.walk(cond, ctx);
                self.walk(then_branch, ctx);
                if let Some(b) = else_branch {
                    self.walk(b, ctx);
                }
            }
            Expr::While { cond, body, .. } => {
                self.walk(cond, ctx);
                self.walk(body, ctx);
            }
            Expr::For {
                var, iter, body, ..
            } => {
                self.bind_local(var);
                self.walk(iter, ctx);
                self.walk(body, ctx);
            }
            Expr::Return { value: Some(v), .. } => {
                self.walk(v, ctx);
            }
            Expr::Return { value: None, .. } => {}
            Expr::Ok { value, .. }
            | Expr::Err { value, .. }
            | Expr::Panic { value, .. }
            | Expr::Try { value, .. }
            | Expr::IsOk { value, .. }
            | Expr::IsErr { value, .. } => self.walk(value, ctx),
            Expr::OrDie { value, default, .. } => {
                self.walk(value, ctx);
                self.walk(default, ctx);
            }
            Expr::Array { items, .. } => {
                for x in items {
                    self.walk(x, ctx);
                }
            }
            Expr::Dict { entries, .. } => {
                for (k, v) in entries {
                    self.walk(k, ctx);
                    self.walk(v, ctx);
                }
            }
            Expr::Match {
                value,
                clauses,
                default,
                ..
            } => {
                self.walk(value, ctx);
                for c in clauses {
                    self.walk(&c.body, ctx);
                }
                self.walk(default, ctx);
            }
            _ => {}
        }
    }

    fn walk_call(&mut self, name: &str, args: &'a [Expr], span: &Span, ctx: &WalkCtx) {
        // ── 规则 ①:这个调用点是不是「宿主挂起点成员在任务体之外」? ──
        if let Some(member) = self.host_suspend_member(name) {
            if self.is_outside_task(ctx, member) {
                self.diags.push(TypeDiag::new(
                    TypeDiagKind::HostSuspendOutsideTask {
                        member: member.to_string(),
                    },
                    span.clone(),
                ));
            }
        }
        // ── 实参 ──
        match name {
            // `SPAWN(fn)` ⇒ `fn` 是**任务体** ⇒ 深度 `Some(0)`。
            "SPAWN" => {
                for (i, a) in args.iter().enumerate() {
                    if i == 0 {
                        self.walk_task_body(a, span, ctx);
                    } else {
                        self.walk(a, ctx);
                    }
                }
            }
            // `SCOPE(fn)` ⇒ `fn` 是**作用域体**(运行期:`builtin_scope`
            // 先 `enter_nested_closure_frame` 再调它)⇒ 深度 = 当前 +1。
            "SCOPE" => {
                for (i, a) in args.iter().enumerate() {
                    if i == 0 {
                        self.walk_scope_body(a, ctx);
                    } else {
                        self.walk(a, ctx);
                    }
                }
            }
            // `TEST_BUBBLE(body)` ⇒ 气泡**只在这一层** ⇒ `SLEEP_ASYNC`
            // 在里面**不是**挂起点成员。
            "TEST_BUBBLE" => {
                for (i, a) in args.iter().enumerate() {
                    if i == 0 {
                        self.walk_bubble_body(a, ctx);
                    } else {
                        self.walk(a, ctx);
                    }
                }
            }
            // `TIMEOUT(ms, body)` ⇒ `body` 是**原生回调**。
            "TIMEOUT" => {
                for (i, a) in args.iter().enumerate() {
                    if i == 1 {
                        self.walk_native_callback(a, ctx);
                    } else {
                        self.walk(a, ctx);
                    }
                }
            }
            _ => {
                for a in args {
                    self.walk(a, ctx);
                }
            }
        }
        // ── 调**用户自定义**的函数 ⇒ 它的体在**调用点**的深度 +1 ──
        //
        // ⚠ 运行期:每次闭包调用都 `enter_nested_closure_frame` ⇒ 被调的
        //   闭包体永远比调用点深一层 ⇒ 任务体里调一个辅助函数,那个函数
        //   体就是「深一层」⇒ 里面的挂起点成员**不在任务体内**。
        if !matches!(name, "SPAWN" | "SCOPE" | "TEST_BUBBLE" | "TIMEOUT") {
            if let Some(f) = self.fn_defs.get(name).copied() {
                self.expand_fn(name, f, ctx);
            }
        }
    }

    /// `SPAWN(fn)` 的**任务体**:深度 `Some(0)`(= 运行期 `run_one_task`)。
    fn walk_task_body(&mut self, a: &'a Expr, spawn_span: &Span, ctx: &WalkCtx) {
        let Some(fun) = self.resolve_fun(a) else {
            // 认不出那个「函数」(比如实参是个表达式)⇒ 不当任务体看
            // (保守:宁可漏报,不可误报)。
            self.walk(a, ctx);
            return;
        };
        let id = (spawn_span.line_start, spawn_span.col_start);
        self.task_frame_seq += 1;
        self.tasks.push(TaskFrame {
            id: self.task_frame_seq,
            refs: std::collections::BTreeSet::new(),
            locals: HashSet::new(),
        });
        let inner = WalkCtx {
            depth: Some(0),
            in_bubble: ctx.in_bubble,
            fn_stack: ctx.fn_stack.clone(),
        };
        self.walk_fun_body(fun, &inner);
        let frame = self.tasks.pop().expect("task frame pushed above");
        for name in frame.refs {
            self.cell_tasks.entry(name).or_default().insert(id);
        }
    }

    /// `SCOPE(fn)` 的**作用域体**:深度 = 当前 +1(`None` 粘住)。
    fn walk_scope_body(&mut self, a: &'a Expr, ctx: &WalkCtx) {
        let Some(fun) = self.resolve_fun(a) else {
            self.walk(a, ctx);
            return;
        };
        let inner = ctx.closure_child();
        self.walk_fun_body(fun, &inner);
    }

    /// `TEST_BUBBLE(body)` 的**气泡体**:原生回调 ⇒ 深度
    /// `Some(当前 +1)`(`None` ⇒ `Some(1)`,与运行期
    /// `call_with_tokens` 一致),且**气泡内**。
    fn walk_bubble_body(&mut self, a: &'a Expr, ctx: &WalkCtx) {
        let Some(fun) = self.resolve_fun(a) else {
            self.walk(a, ctx);
            return;
        };
        let inner = WalkCtx {
            depth: Some(ctx.depth.map_or(1, |k| k + 1)),
            in_bubble: true,
            fn_stack: ctx.fn_stack.clone(),
        };
        self.walk_fun_body(fun, &inner);
    }

    /// **原生回调**(`TIMEOUT` 的 body 等):深度 `Some(当前 +1)`。
    fn walk_native_callback(&mut self, a: &'a Expr, ctx: &WalkCtx) {
        let Some(fun) = self.resolve_fun(a) else {
            self.walk(a, ctx);
            return;
        };
        let inner = WalkCtx {
            depth: Some(ctx.depth.map_or(1, |k| k + 1)),
            in_bubble: ctx.in_bubble,
            fn_stack: ctx.fn_stack.clone(),
        };
        self.walk_fun_body(fun, &inner);
    }

    /// 展开一个**命名函数**的体:深度 = 调用点 +1(`None` 粘住)。
    fn expand_fn(&mut self, name: &str, fun: &'a Expr, ctx: &WalkCtx) {
        // 递归 ⇒ 不再展开(否则无限递归)。
        if ctx.fn_stack.iter().any(|n| n == name) {
            return;
        }
        // ── [SR-044] 记忆化:同一组合只展开**一次** ──
        //
        // 修的是**「算了几次」**,不是「算出什么」:键(见 [`ExpandKey`])把
        // 决定这次展开结果的**全部**输入都钉住了 ⇒ 第二次遇到同一组合时,
        // 跳过的那次**不可能**产生新的效果:
        //
        // * 规则 ① 的诊断:`finish()` 按 (行, 列, 成员名) **去重** ⇒ 重复
        //   走查同一条调用点产出的是同一条诊断 ⇒ 去重后**逐字相同**;
        // * 规则 ② 的记账:引用名落进**集合**(`refs` / `cell_tasks` 都是
        //   `BTreeSet`)⇒ 重复记同一遍**不改变**结果;而「遮蔽」判定只依赖
        //   `locals`,`locals` **只增不减** ⇒ 同一次展开里,第一次记下的
        //   名字集合**包含**后面几次可能记的 ⇒ 跳过后面几次不改变结果;
        // * 局部绑定的遮蔽:`bind_local` 往**所有**在栈上的帧写同一个名字
        //   ⇒ 重复写**不改变**结果。
        //
        // ⚠ 键里**必须有** `task_frame`:同一个函数在**两个任务体**里展开
        //   时,规则 ② 的记账落点**不同**(各自的任务帧)⇒ 少了这一维就会
        //   让第二个任务**收不到**那个引用 ⇒ **漏报**规则 ②。
        let key = ExpandKey {
            name: name.to_string(),
            depth: ctx.depth,
            in_bubble: ctx.in_bubble,
            fn_stack: ctx.fn_stack.clone(),
            task_frame: self.current_task_frame(),
        };
        if !self.expanded.insert(key) {
            // 已经展开过 ⇒ 这次**不再走查函数体**。
            return;
        }
        let mut stack = ctx.fn_stack.clone();
        stack.push(name.to_string());
        let inner = WalkCtx {
            depth: ctx.depth.map(|k| k + 1),
            in_bubble: ctx.in_bubble,
            fn_stack: stack,
        };
        // ── 计量点:函数体**被走查**的地方(不是调用点)──
        note_named_fn_body_walk();
        self.walk_fun_body(fun, &inner);
    }

    /// 当前**最内层任务帧**的编号(不在任何任务体内 ⇒ `0`)。
    fn current_task_frame(&self) -> u64 {
        self.tasks.last().map(|f| f.id).unwrap_or(0)
    }

    /// 走一个 `FUN` 表达式的**体**(深度**就是**给定的那个 —— 调用方
    /// 已经算好了)。
    fn walk_fun_body(&mut self, fun: &'a Expr, ctx: &WalkCtx) {
        let Expr::Fun { params, body, .. } = fun else {
            return;
        };
        for p in params {
            self.bind_local(&p.name);
        }
        self.walk(body, ctx);
    }

    /// 「那个实参是不是一个函数?」—— 字面量闭包,或**命名**函数。
    fn resolve_fun(&self, a: &'a Expr) -> Option<&'a Expr> {
        match a {
            Expr::Fun { .. } => Some(a),
            Expr::Var(n, _) => self.fn_defs.get(n).copied(),
            _ => None,
        }
    }

    // ── 判据 ────────────────────────────────────────────────────────

    /// 这个调用是不是**宿主挂起点成员**?返回它的**成员名**。
    ///
    /// ⚠ 用户自己绑定了同名 ⇒ 它是用户闭包,不是标准库成员 ⇒ 不是。
    ///
    /// [SR-047 / 裁决] **必须真的从 `wlwl:std*` 导入过**才认这个成员。
    ///
    /// 规范依据:语言核心册 **§10.1**「命名空间成员…的名字**必须**经 `IMPORT`
    /// 导入」+ 附录 A.2(`name_array` 可空,但规范里**没有**「整模块导入」这条
    /// 形态)⇒ 静态层与运行期同口径:**没导入过**的名字在运行期是 `E0020`
    /// (未定义名字)⇒ 静态层**不得**再给它一条并发契约诊断 —— 那会把用户
    /// 引去修并发,而它真正的错是「没导入」。
    ///
    /// ⚠ 此前这里是 `unwrap_or(name)` **兜底**:按**调用点的拼写**认成员,
    ///   不看有没有导入过 ⇒ 对**本就非法**的程序给出一条误导性诊断
    ///   (运行期报 `E0020`,静态层报并发契约诊断 ⇒ 两种修法摆在一起)。
    ///
    /// ⚠ **判据的口径没变**:成员**是不是**宿主挂起点成员,仍由
    ///   [`HOST_SUSPEND_MEMBERS`] 判;本函数只多问一句「**它被导入过吗**」。
    fn host_suspend_member(&self, name: &str) -> Option<&'static str> {
        if self.user_bindings.contains(name) {
            return None;
        }
        // ⚠ `std_imports` 只收 `wlwl:std*` 的导入(见 `collect_defs` 的
        //   `Expr::Import` 分支)⇒ 「查得到」就等于「真的导入过」。
        let member = self.std_imports.get(name).map(|s| s.as_str())?;
        HOST_SUSPEND_MEMBERS.iter().copied().find(|m| *m == member)
    }

    /// 这个调用点是不是「宿主挂起点成员在任务体之外」?
    ///
    /// ⚠ **判据逐条对齐运行期**(`Evaluator::host_suspend_outside_task`):
    ///   * `Some(k >= 1)` ⇒ 已嵌套进更深的闭包 ⇒ **不在任务体内** ⇒ 报;
    ///   * `Some(0)`      ⇒ 任务体自己的顶层语句 ⇒ **合法**;
    ///   * `None`         ⇒ 不在任何任务体帧内(模块顶层)⇒ **不动**
    ///     (那条由既有的「挂起信号逃到顶层」通路处理)。
    ///
    /// ⚠ **气泡豁免**:气泡内的 `SLEEP_ASYNC` **不是**挂起点成员
    ///   (运行期:`is_host_suspend_member` 判 `clock_bubble.is_none()`)
    ///   ⇒ 静态层跟着豁免,否则会把**合法**程序判死。
    fn is_outside_task(&self, ctx: &WalkCtx, member: &str) -> bool {
        if member == "SLEEP_ASYNC" && ctx.in_bubble {
            return false;
        }
        matches!(ctx.depth, Some(k) if k >= 1)
    }

    /// 一次**名字引用**:它是不是碰了一个「模块顶层的可变绑定」?
    fn note_reference(&mut self, name: &str) {
        if !self.module_muts.contains_key(name) {
            return;
        }
        let Some(frame) = self.tasks.last_mut() else {
            return;
        };
        // 任务体**自己**绑了同名 ⇒ 那是另一个绑定,不算共享。
        if frame.locals.contains(name) {
            return;
        }
        frame.refs.insert(name.to_string());
    }

    /// 一次**绑定**:它是不是遮住了当前任务体里的同名引用?
    fn bind_local(&mut self, name: &str) {
        for frame in self.tasks.iter_mut() {
            frame.locals.insert(name.to_string());
        }
    }

    // ── 收尾 ────────────────────────────────────────────────────────

    fn finish(self) -> ConcurrencyFindings {
        // 规则 ①:同一处调用可能被走查多遍(函数定义处 + 调用处)⇒
        // 按 (行, 列, 成员名) 去重,再按 (行, 列) 排序。
        let mut seen: HashSet<(u32, u32, String)> = HashSet::new();
        let mut diags: Vec<TypeDiag> = Vec::new();
        for d in self.diags.into_iter() {
            let TypeDiagKind::HostSuspendOutsideTask { member } = &d.kind else {
                continue;
            };
            let key = (d.span.line_start, d.span.col_start, member.clone());
            if seen.insert(key) {
                diags.push(d);
            }
        }
        diags.sort_by_key(|d| (d.span.line_start, d.span.col_start));

        // 规则 ②:被**两个及以上任务实例**引用的模块顶层可变绑定。
        let mut notices: Vec<StaticNotice> = Vec::new();
        for (name, span) in &self.module_muts {
            let Some(tasks) = self.cell_tasks.get(name) else {
                continue;
            };
            if tasks.len() < 2 {
                continue;
            }
            notices.push(StaticNotice {
                name: SHARED_MUTABLE_BINDING,
                message: format!(
                    "module-level mutable binding `{name}` is read/written by {} tasks — \
                     tasks must not exchange data through a shared mutable cell \
                     (give each task its own state and pass messages over CHANNEL_* instead)",
                    tasks.len()
                ),
                span: span.clone(),
            });
        }
        notices.sort_by_key(|n| (n.span.line_start, n.span.col_start));

        ConcurrencyFindings { diags, notices }
    }
}

/// 模式(pattern)里绑定的名字。
fn pattern_names(p: &Pattern) -> Vec<String> {
    fn go(p: &Pattern, out: &mut Vec<String>) {
        match p {
            Pattern::Ident(n, _) => out.push(n.clone()),
            Pattern::Wildcard(_) | Pattern::Literal(_, _) => {}
            Pattern::Array(items, rest, _) => {
                for i in items {
                    go(i, out);
                }
                if let Some(r) = rest {
                    go(r, out);
                }
            }
            Pattern::Dict(entries, _) => {
                for (_, sp) in entries {
                    go(sp, out);
                }
            }
            Pattern::Constructor { inner, .. } => go(inner, out),
        }
    }
    let mut out = Vec::new();
    go(p, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use wlwl_ast::TypeAnnotation;
    use wlwl_parser::parse;

    fn check(src: &str) -> Vec<TypeDiag> {
        let ast = parse(src, "check.wll").expect("fixture must parse");
        check_program(&ast)
    }

    /// 取一个形参上的类型注解。
    fn ann_of(annotation: &str) -> TypeAnnotation {
        let src = format!("FUN((x: {annotation}), x);");
        let expr = parse(&src, "check.wll").expect("annotation must parse");
        let Expr::Fun { params, .. } = expr else {
            panic!("expected a FUN expression");
        };
        params[0]
            .type_annotation
            .clone()
            .expect("param carries an annotation")
    }

    fn codes(src: &str) -> Vec<String> {
        check(src)
            .iter()
            .map(|d| match d.kind.codes() {
                Some((e, _)) => e.as_str().to_string(),
                None => "<unmapped>".to_string(),
            })
            .collect()
    }

    // ---- 默认关闭时零诊断(锁测试:default_off_zero_diag 的库侧) ----

    #[test]
    fn unannotated_program_produces_no_diagnostics() {
        // A3 的核心验收:未标注程序开启后也不误报。Dynamic 顶/底元保证
        // 这一点,这里锁住它。
        let src = r#"
        LET(x, 1);
        LET(y, "s");
        LET(add, FUN((a, b), +(a, b)));
        LET(z, add(x, y));
        PRINT(z);
        "#;
        assert_eq!(check(src), vec![]);
    }

    #[test]
    fn builtin_calls_are_not_checked_without_a6prime() {
        // 纪律 2:A6′ 之前内建返回类型不可知 -> Dynamic -> 不报。
        let src = r#"
        LET(x: INTEGER, INT("42"));
        LET(s: STRING, STR(42));
        "#;
        assert_eq!(check(src), vec![]);
    }

    // ---- E0110:注解失配 ----

    #[test]
    fn annotation_mismatch_is_reported() {
        let diags = check(r#"LET(x: INTEGER, "not an int");"#);
        assert_eq!(codes(r#"LET(x: INTEGER, "not an int");"#), ["E0110"]);
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].message(),
            "annotation mismatch: expected `INTEGER`, found `STRING`"
        );
    }

    #[test]
    fn integer_widening_to_float_is_accepted() {
        // ADR-0010 的 silent upcast:静态层必须一致。
        assert_eq!(check("LET(x: FLOAT, 1);"), vec![]);
        // 收窄方向仍然拒绝。
        assert_eq!(codes("LET(x: INTEGER, 1.5);"), ["E0110"]);
    }

    #[test]
    fn nested_container_mismatch_is_reported() {
        assert_eq!(codes(r#"LET(x: ARRAY[INTEGER], ["a"]);"#), ["E0110"]);
        assert_eq!(
            codes(r#"LET(x: DICT[STRING, INTEGER], [1, 2]);"#),
            ["E0110"]
        );
        // 元素类型一致则通过。
        assert_eq!(check(r#"LET(x: ARRAY[INTEGER], [1, 2, 3]);"#), vec![]);
    }

    // ---- E0111:调用失配 ----

    #[test]
    fn call_arg_mismatch_is_reported() {
        let src = r#"
        LET(f, FUN((a: INTEGER), a));
        f("nope");
        "#;
        assert_eq!(codes(src), ["E0111"]);
        assert_eq!(
            check(src)[0].message(),
            "call argument 0 mismatch: expected `INTEGER`, found `STRING`"
        );
    }

    #[test]
    fn call_arity_mismatch_is_reported() {
        let src = r#"
        LET(f, FUN((a: INTEGER, b: INTEGER), a));
        f(1);
        "#;
        assert_eq!(codes(src), ["E0111"]);
        assert_eq!(
            check(src)[0].message(),
            "call arity mismatch: expected 2 argument(s), found 1"
        );
    }

    #[test]
    fn never_called_annotated_function_is_still_checked() {
        // 静态检查的全部意义:没被调用过的函数,签名错误也必须报出来
        // ——这正是运行时 `E0033` 永远发现不了的情况。
        assert_eq!(
            codes("LET(f, FUN((a: INTEGER) : INTEGER, \"wrong\"));"),
            ["E0112"]
        );
        // 没有返回注解就不判返回 —— 未标注即回退 Dynamic。
        assert_eq!(check(r#"LET(f, FUN((a: INTEGER), "wrong"));"#), vec![]);
    }

    // ---- E0112:返回类型失配 ----

    #[test]
    fn return_mismatch_is_reported() {
        let src = r#"
        LET(f, FUN((a): STRING, 42));
        "#;
        assert_eq!(codes(src), ["E0112"]);
        assert_eq!(
            check(src)[0].message(),
            "return type mismatch: expected `STRING`, found `INTEGER`"
        );
    }

    #[test]
    fn nested_function_return_is_not_judged_by_outer_signature() {
        // returns 栈的作用:内层 RETURN 不受外层返回注解误伤。
        let src = concat!(
            "LET(outer, FUN(() : STRING, ",
            "LET(inner, FUN(() : INTEGER, 7)); ",
            "IF(==(inner(), 7), \"ok\", \"no\");",
            "));"
        );
        assert_eq!(check(src), vec![]);
    }

    // ---- 不重复报告未定义名字(纪律 3) ----

    #[test]
    fn undefined_names_are_left_to_the_parser_lint_pass() {
        assert_eq!(check("PRINT(nonexistent);"), vec![]);
    }

    // ---- 作用域正确性 ----

    #[test]
    fn shadowed_names_resolve_to_the_innermost_binding() {
        let src = r#"
        LET(f, FUN((a: INTEGER),
            LET(g, FUN((b: STRING), b));
            g(1)
        ));
        f(2);
        "#;
        assert_eq!(codes(src), ["E0111"]);
    }

    #[test]
    fn recursive_named_function_binds_its_own_signature() {
        let src = concat!(
            "LET(fact, FUN((n: INTEGER) : INTEGER, ",
            "IF(<(n, 1), 1, *(n, fact(-(n, 1))));",
            "));"
        );
        assert_eq!(check(src), vec![]);
    }

    #[test]
    fn block_tail_expression_is_the_return_value() {
        // spec v0.9 §4.4:括号序列的值 = 最后一个表达式的值。
        // 尾表达式也必须过返回注解这一关。
        // 尾表达式是 "ok" -> String,与注解一致,不报。
        assert_eq!(check("LET(f, FUN(() : STRING, (1; \"ok\";)));"), vec![]);
        // 尾表达式是 42 -> Integer,失配。
        assert_eq!(codes("LET(f, FUN(() : STRING, (1; 42);));"), ["E0112"]);
    }

    #[test]
    fn explicit_return_and_tail_are_not_double_reported() {
        // 显式 `RETURN` 走 returns 栈,尾表达式是 RETURN 时值为 Dynamic,
        // 两条路径只应报一次。
        let src = "LET(f, FUN(() : STRING, RETURN(42)));";
        assert_eq!(codes(src), ["E0112"]);
    }

    #[test]
    fn diagnostics_carry_the_source_location() {
        let diags = check("LET(x, 1);\nLET(y: INTEGER, \"s\");");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].span.file, "check.wll");
        assert_eq!(diags[0].span.line_start, 2);
    }

    #[test]
    fn interpolation_is_traversed() {
        // `${...}` 内藏的注解失配不能被漏掉。
        // 插值里嵌一个调用,实参失配必须被报出来。
        // (不能写 `${g("bad")}` —— 嵌套双引号会打断 WLWL 的词法。)
        let src = concat!(
            "LET(bad, \"oops\"); ",
            "LET(g, FUN((a: INTEGER), a)); ",
            "LET(s, \"value: ${g(bad)}\");"
        );
        assert_eq!(codes(src), ["E0111"]);
    }

    // ---- A4:OPTION[T] 注解糖语义 ----

    #[test]
    fn option_accepts_its_two_runtime_witnesses() {
        // 规范端见证:`NULL`("就是没有")与 `RESULT`("或者是一个 T")。
        // spec §2.1 的 13 个运行时类型里没有 OPTION,所以 `Option<T>`
        // 必须有运行时见证,否则用户写不出、也判不了。
        assert_eq!(check("LET(x: OPTION[INTEGER], NULL);"), vec![]);
        assert_eq!(check("LET(x: OPTION[INTEGER], OK(1));"), vec![]);
        // 容器层上的 OPTION 也成立(递归使用一致规则)。
        assert_eq!(check("LET(x: OPTION[ARRAY[INTEGER]], OK([1, 2]));"), vec![]);
    }

    #[test]
    fn option_rejects_a_bare_t() {
        // 反向保护:若裸 `T` 也通过,OPTION 就退化成 T 的别名,
        // 失去全部意义。
        assert_eq!(codes("LET(x: OPTION[INTEGER], 1);"), ["E0110"]);
        assert_eq!(codes(r#"LET(x: OPTION[INTEGER], "s");"#), ["E0110"]);
        // OK 侧类型不匹配时仍报失配。
        assert_eq!(codes(r#"LET(x: OPTION[INTEGER], OK("s"));"#), ["E0110"]);
    }

    #[test]
    fn option_sugar_does_not_leak_into_other_annotations() {
        // `satisfies_annotation` 只多认 OPTION 一种糖,其余全部走
        // `is_assignable_to` 的结构规则 —— 两层不得混淆。
        // 空值就是不能填进 RESULT。
        assert_eq!(codes("LET(x: RESULT[INTEGER, STRING], NULL);"), ["E0110"]);
        // 基础类型之间的失配与 OPTION 无关,照报。
        assert_eq!(codes("LET(x: INTEGER, NULL);"), ["E0110"]);
        assert_eq!(codes(r#"LET(x: INTEGER, "s");"#), ["E0110"]);
    }

    // ---- A4:RESULT[T, E] 解包族 ----

    /// 一个错误侧未知的 `RESULT` 形参。
    /// 只能靠注解构造:`OK[e]` 的映射是 `Result(T, Dynamic)`,
    /// `ERR[e]` 是 `Result(Dynamic, E)`,源码里没有写法把**两侧都**
    /// 具体化的 RESULT —— 这也正是下面那条 deferral 的依据。
    const R_DYN: &str = "RESULT[INTEGER, DYNAMIC]";

    #[test]
    fn try_unwraps_the_ok_payload() {
        // spec §8.3:`TRY(x)` 在 `OK(v)` 时取 `v`。运行时
        // `Value::Ok(v) => Outcome::normal(*v)`(eval lib.rs:7301),静态层必须一致。
        let ok = format!("LET(f, FUN((r: {R_DYN}) : INTEGER, TRY(r)));");
        assert_eq!(check(&ok), vec![]);
        // 反证:改成 STRING 就必须报 E0112。如果 TRY 不解包
        // (落 Dynamic),这两条的行为会完全一样,差异本身就是
        // 解包生效的证明。
        let bad = format!("LET(f, FUN((r: {R_DYN}) : STRING, TRY(r)));");
        assert_eq!(codes(&bad), ["E0112"]);
    }

    #[test]
    fn unwrap_family_is_special_cased_through_the_call_path() {
        // UNWRAP / UNWRAP_OR / ERR_PAYLOAD 是**普通内建**(不是 lexer 关键字),
        // 必须在 check_call 特判才能推导出载荷类型。
        let ok_unwrap = format!("LET(f, FUN((r: {R_DYN}) : INTEGER, UNWRAP(r)));");
        assert_eq!(check(&ok_unwrap), vec![]);
        let ok_or = format!("LET(f, FUN((r: {R_DYN}) : INTEGER, UNWRAP_OR(r, 0)));");
        assert_eq!(check(&ok_or), vec![]);
        let err = r#"LET(f, FUN((r: RESULT[DYNAMIC, STRING]) : STRING, ERR_PAYLOAD(r)));"#;
        assert_eq!(check(err), vec![]);
        let err_wrong_ret =
            r#"LET(f, FUN((r: RESULT[DYNAMIC, STRING]) : INTEGER, ERR_PAYLOAD(r)));"#;
        assert_eq!(codes(err_wrong_ret), ["E0112"]);
        let wrong_ret = format!("LET(f, FUN((r: {R_DYN}) : STRING, UNWRAP(r)));");
        assert_eq!(codes(&wrong_ret), ["E0112"]);
        // 反过来,取「另一侧未知」的那一侧**不给结论**:值可能根本不是
        // `ERR`,此时运行时会报 `E0030`。静态层不猜。
        let inconclusive = format!("LET(f, FUN((r: {R_DYN}) : STRING, ERR_PAYLOAD(r)));");
        assert_eq!(check(&inconclusive), vec![]);
    }

    #[test]
    fn unwrap_defers_when_both_result_sides_are_concrete() {
        // 两侧都具体化 → OK/ERR 是运行期分支,静态层无从知
        // 走哪一支 → 不报(落 Dynamic)。此路径源码里到不了
        // (注解构造两侧都具体化的 RESULT 需要两个构造式),
        // 故直接测 `unwrap_side`。
        let both = Ty::Result(Box::new(Ty::Integer), Box::new(Ty::String));
        assert_eq!(unwrap_side(&both, Side::Ok), Ty::Dynamic);
        assert_eq!(unwrap_side(&both, Side::Err), Ty::Dynamic);
        // 对照:只有一侧未知时才有结论。
        let ok_known = Ty::Result(Box::new(Ty::Integer), Box::new(Ty::Dynamic));
        assert_eq!(unwrap_side(&ok_known, Side::Ok), Ty::Integer);
        assert_eq!(unwrap_side(&ok_known, Side::Err), Ty::Dynamic);
        let err_known = Ty::Result(Box::new(Ty::Dynamic), Box::new(Ty::String));
        assert_eq!(unwrap_side(&err_known, Side::Err), Ty::String);
        assert_eq!(unwrap_side(&err_known, Side::Ok), Ty::Dynamic);
    }

    #[test]
    fn unwrap_on_non_result_or_wrong_arity_is_left_to_the_runtime() {
        // 非 RESULT 交给运行时报 `E0030`;静态层不重复报,也不猜。
        assert_eq!(check("LET(f, FUN((r) : INTEGER, UNWRAP(1)));"), vec![]);
        // 元数不对也交给运行时。
        let both = format!("LET(f, FUN((r: {R_DYN}) : INTEGER, UNWRAP(r, 0)));");
        assert_eq!(check(&both), vec![]);
    }

    // ---- A4:容器嵌套边界 ----

    #[test]
    fn container_mismatch_is_reported_at_the_failing_depth() {
        // 递归一层层比,错在哪层就在哪层报。
        assert_eq!(
            codes(r#"LET(x: ARRAY[ARRAY[INTEGER]], [["a"]]);"#),
            ["E0110"]
        );
        // A2′(Step 4)起改为**逐元素**报,所以两个坏元素是两条诊断。
        assert_eq!(codes("LET(x: ARRAY[STRING], [1, 2]);"), ["E0110", "E0110"]);
        // 键侧不接收期望类型(下推会把字面量按期望错误定型),但键类型仍
        // 参与整体比较 —— 所以「声明 STRING 键却是整数」这类失配照报。
        assert_eq!(codes("LET(x: DICT[STRING, INTEGER], [1, 2]);"), ["E0110"]);
        assert_eq!(codes("LET(x: INTEGER, [1, 2]);"), ["E0110"]);
        // 深层正确的容器不报。
        assert_eq!(check("LET(x: ARRAY[ARRAY[INTEGER]], [[1], [2]]);"), vec![]);
        assert_eq!(
            check(r#"LET(x: DICT[STRING, ARRAY[INTEGER]], ["a": [1]]);"#),
            vec![]
        );
    }

    #[test]
    fn heterogeneous_nesting_is_silent_only_without_a_declared_element_type() {
        // A2′(Step 4)把这条的性质**分成了两半**,本测试随之修订:
        //
        // 1. **无声明元素类型**时,异构元素统一为 `Dynamic` → 静默。
        //    这是「不误报优先」的直接后果,必须锁住:高度嵌套下的异构值
        //    不应被误报。
        assert_eq!(codes(r#"LET(x, [[1], ["b"]]);"#), Vec::<String>::new());
        assert_eq!(codes(r#"LET(x, [1, "b"]);"#), Vec::<String>::new());
        // 2. **有声明元素类型**时,异构不再被 `Dynamic` 吞掉 —— A2′ 把期望
        //    元素类型逐项下推,`ARRAY[INTEGER]` 里放数组会被逐元素报出来。
        //    这是 A2′ 带来的**新增检出能力**,不是回归。两个元素都违规,
        //    所以是两条(逐元素定位,而不是笼统的整体一条)。
        assert_eq!(
            codes(r#"LET(x: ARRAY[INTEGER], [[1], ["b"]]);"#),
            ["E0110", "E0110"]
        );
        // 嵌套数组的声明元素类型必须是数组,不是元素类型。
        assert_eq!(codes(r#"LET(x: ARRAY[INTEGER], ["a"]);"#), ["E0110"]);
    }

    #[test]
    fn fun_type_contravariance_is_enforced_on_params() {
        // 形参逆变:被调方的形参能接住实参,才算安全。
        // 用真实的数值 ladder(INTEGER → FLOAT 安全放宽)做见证 ——
        // 不能用 Dynamic:它是顶底元,只要任一侧是 Dynamic,逆变
        // 就退化为恒真,那时逆变不可验证。
        let accepts_int = Ty::Fun {
            params: vec![Ty::Integer],
            ret: Box::new(Ty::String),
        };
        let accepts_float = Ty::Fun {
            params: vec![Ty::Float],
            ret: Box::new(Ty::String),
        };
        // 接受 Float 的函数可以充当接受 Integer 的函数(调用方传
        // Integer,被调方持为 Float 处理)—— 安全的方向。
        assert!(accepts_float.is_assignable_to(&accepts_int));
        // 反向不安全:只能处理 Integer 的函数冒充一个会传 Float 的位置。
        assert!(!accepts_int.is_assignable_to(&accepts_float));
        // 返回类型协变,同样用数值 ladder 做见证。
        let ret_int = Ty::Fun {
            params: vec![Ty::Integer],
            ret: Box::new(Ty::Integer),
        };
        let ret_float = Ty::Fun {
            params: vec![Ty::Integer],
            ret: Box::new(Ty::Float),
        };
        // 返回 Integer 的可以充当返回 Float 的(调用方按 Float 接收,
        // 而 INTEGER -> FLOAT 是安全放宽)。
        assert!(ret_int.is_assignable_to(&ret_float));
        // 返回 Float 的不能充当返回 Integer 的:那是收窄。
        assert!(!ret_float.is_assignable_to(&ret_int));
        // 返回 Dynamic 时双向皆真 —— 这是 `Dynamic` 作为顶底元的必然结果,
        // 不是逆变/协变规则的例外,故此处不作为见证。
    }

    // ---- A4 明确提后 / 需注意的现状 ----

    #[test]
    fn dict_key_type_constraint_is_not_checked_statically() {
        // spec §2.1:字典键必须是 STRING / INTEGER。A4 **不**做这项
        // 静态检查 —— 因为 D-1 只分配了 E0110-E0112 / W0110-W0112
        // 三个条件,本项无码可用;而 build plan §4.1 草案已预留
        // E0113-E0115 给模块签名。报错时必须先分配码号,否则就违
        // 破了本 ADR「凭空分配诊断码是破坏性变更」这一纪律。
        assert_eq!(
            check(r#"LET(m: DICT[BOOLEAN, STRING], [TRUE: "x"]);"#),
            vec![]
        );
    }

    #[test]
    fn arrow_function_type_syntax_silently_degrades_instead_of_erroring() {
        // 重要的现状记录。原判断是「写 `FUN(T) -> U` 会报
        // `E0010`」——**错的**。实测:`parse_type_annotation` 把类型区采集成
        // 平铺 token 列,而 `parse_type_expr_from_pieces` 在解析完 `FUN` 头后把剩余
        // pieces 直接拼成一个 **`Named`**,不报错。
        // 即:箭头形式不是被拒绝,而是**静默地被吸收成一个无意义类型名**。
        // 用户不会看到任何错误,也不会得到任何检查。
        let ast = wlwl_parser::parse("FUN((f: FUN(INTEGER) -> STRING), 1);", "check.wll")
            .expect("the arrow form is NOT rejected — it parses");
        let Expr::Fun { params, .. } = ast else {
            panic!("expected FUN");
        };
        let ann = params[0].type_annotation.as_ref().expect("annotation");
        let ty = Ty::from_type_expr(&ann.expr);
        // 它落成了一个将整段原文拼进去的无意义名。
        //
        // [v0.10.1 / R10-020] name 里现在**带着头** `FUN` 了。旧写法只拼
        // 剩余 token(`( INTEGER ) - > STRING`),把 `parse_expr` 已消费的
        // 类型头扔掉 —— 头一丢,formatter 就再也写不回能解析的源码(见
        // `wlwl-parser` 里 `parse_type_expr_from_pieces` 的注释)。
        // 本测试的**意图**没变:箭头形式仍然是被静默吸收,不是被拒绝。
        assert_eq!(
            ty,
            Ty::Named {
                name: "FUN ( INTEGER ) - > STRING".into(),
                args: vec![]
            },
            "arrow form must keep degrading silently until D-5 adds `->`, \
             and the absorbed name must keep the head so fmt can round-trip it"
        );
        // 对照:方括号形式 `FUN[T, ...]` 是**能解析**的,并映射到
        // `Ty::Fun`(形参取全部类型参数,返回类型为 Dynamic)。
        assert_eq!(
            Ty::from_type_expr(&ann_of("FUN[INTEGER, STRING]").expr),
            Ty::Fun {
                params: vec![Ty::Integer, Ty::String],
                ret: Box::new(Ty::Dynamic)
            }
        );
    }

    // ---- A2′:期望类型向下传播(Step 4) ----

    #[test]
    fn a2p_container_elements_are_typed_by_the_declared_element_type() {
        // A2′ 的主要收益是**推断精度**,不只是多抓错。声明了元素类型时,
        // 字面量按期望定型,推断结果不再是笼统的 `Dynamic`。
        // `1` 遇 `ARRAY[FLOAT]` 期望 → 直接定为 FLOAT,整体通过。
        assert_eq!(check("LET(x: ARRAY[FLOAT], [1]);"), vec![]);
        // 逐元素失配现在指向**具体那一项**,而不是笼统的整体类型差。
        let diags = check(r#"LET(x: ARRAY[INTEGER], [1, "a"]);"#);
        assert_eq!(
            diags.len(),
            1,
            "one bad element must yield exactly one diagnostic"
        );
        assert_eq!(
            diags[0].message(),
            "annotation mismatch: expected `INTEGER`, found `STRING`"
        );
        // 同一个问题**不得**被报两次(元素级 + 整体级)。
        assert_eq!(
            codes(r#"LET(x: ARRAY[ARRAY[INTEGER]], [["a"]]);"#),
            ["E0110"]
        );
    }

    #[test]
    fn a2p_call_arguments_receive_the_callee_param_types() {
        // 实参按被调签名的形参类型下推。
        let src = concat!(
            "LET(g, FUN((xs: ARRAY[INTEGER]) : INTEGER, LEN(xs))); ",
            "g([1, \"a\"]);"
        );
        let diags = check(src);
        assert_eq!(diags.len(), 1);
        assert!(
            diags[0].message().contains("annotation mismatch"),
            "{:?}",
            diags[0].message()
        );
        // 正确调用不受影响。
        assert_eq!(check("LET(g, FUN((n: FLOAT), n)); g(1);"), vec![]);
        // 无签名的调用(内建 / 未知名字)不下推,也不误报。
        assert_eq!(check("PRINT(1);"), vec![]);
    }

    #[test]
    fn a2p_lub_joins_numeric_widening_but_never_narrows_dynamic() {
        // 合流取最小公共上界:`INTEGER` 与 `FLOAT` → `FLOAT`。
        assert_eq!(Ty::lub(&Ty::Integer, &Ty::Float), Ty::Float);
        assert_eq!(Ty::lub(&Ty::Float, &Ty::Integer), Ty::Float);
        assert_eq!(Ty::lub(&Ty::String, &Ty::String), Ty::String);
        // 互不相关 → 不猜。
        assert_eq!(Ty::lub(&Ty::String, &Ty::Integer), Ty::Dynamic);
        // 容器按元素合流。
        assert_eq!(
            Ty::lub(
                &Ty::Array(Box::new(Ty::Integer)),
                &Ty::Array(Box::new(Ty::Float))
            ),
            Ty::Array(Box::new(Ty::Float))
        );
        // **Dynamic 只能被合流稀释,不能被收窄**。这是 lub 里唯一一条
        // 反向规则:某一支「不知道」时,结论也必须是「不知道」——
        // 否则会把未标注分支的 Dynamic 凭空变成具体类型。
        assert_eq!(Ty::lub(&Ty::Dynamic, &Ty::Integer), Ty::Dynamic);
        assert_eq!(Ty::lub(&Ty::Integer, &Ty::Dynamic), Ty::Dynamic);
        assert_eq!(Ty::lub(&Ty::Dynamic, &Ty::Dynamic), Ty::Dynamic);
    }

    #[test]
    fn a2p_if_branches_are_joined_instead_of_degrading() {
        // Step 2 时 `IF` 只做「相同才保留」,这里两个分支都会落 Dynamic。
        // A2′ 之后推断出 FLOAT,因而能被 FLOAT 注解接住。
        let src = "LET(x: FLOAT, IF(TRUE, 1, 2.5));";
        assert_eq!(check(src), vec![]);
        // 分支类型不相关 → Dynamic,不报。
        assert_eq!(check("LET(x, IF(TRUE, 1, \"s\"));"), vec![]);
        // 分支合流出 FLOAT,但注解要 STRING → 报。
        assert_eq!(codes("LET(x: STRING, IF(TRUE, 1, 2.5));"), ["E0110"]);
        // 一支**真的**推不出 → 落 Dynamic,不收窄。注意:未标注的
        // `LET(y, 1)` 绑的是**推断出的 INTEGER**,不是 Dynamic;真正落到
        // Dynamic 的是推导不出的调用(内建返回类型要等 A6′)。
        assert_eq!(check("LET(x: STRING, IF(TRUE, LEN([]), 2.5));"), vec![]);
        // 对照:两支都推得出(INTEGER 与 FLOAT)→ 合流 FLOAT,不报。
        assert_eq!(check("LET(y, 1); LET(x: FLOAT, IF(TRUE, y, 2.5));"), vec![]);
    }

    #[test]
    fn a2p_still_never_reports_on_unannotated_programs() {
        // A2′ 的头号验收项:传播深度加大**不得**削弱「不误报」保证。
        let src = r#"
        LET(add, FUN((a, b), +(a, b)));
        LET(f, FUN((xs), add(1, 2)));
        LET(m, ["a": 1, "b": 2]);
        LET(n, f([1, 2, 3]));
        PRINT(m);
        PRINT(n);
        IF(TRUE, PRINT(m), PRINT(n));
        "#;
        assert_eq!(check(src), vec![]);
    }

    // ---- 码映射(D-1) ----

    #[test]
    fn every_emitted_diag_maps_to_a_code() {
        let src = r#"
        LET(a: INTEGER, "s");
        LET(f, FUN((x: INTEGER), x));
        f("s");
        LET(g, FUN((y): STRING, 1));
        "#;
        let diags = check(src);
        assert_eq!(diags.len(), 3);
        for d in &diags {
            assert!(d.to_error().is_some(), "unmapped kind: {:?}", d.kind);
            assert!(d.to_warning().is_some());
        }
    }

    #[test]
    fn warn_and_error_档_use_different_codes() {
        let d = check(r#"LET(x: INTEGER, "s");"#).remove(0);
        assert_eq!(d.to_error().expect("error code").code.as_str(), "E0110");
        let w = d.to_warning().expect("warn code");
        assert_eq!(w.code.as_str(), "W0110");
        assert!(w.code.is_warning());
        assert!(!d.to_error().expect("error").code.is_warning());
    }

    #[test]
    fn unmapped_kinds_decline_to_invent_a_code() {
        // A4 未落地前不预分配码号。
        //
        // [v0.10.1 / R10-029] 这里原本用的是 `TypeArityMismatch`,那个变体
        // 已被删除:它**从来没有生产代码构造点**(唯一的构造在 `mod tests`
        // 里),而且 `codes()` 还返回 `None` —— 就算构造出来也发不出码。
        // 一个既不会被发出、也没有码号的变体只是「看起来有这条检查」,比
        // 没有更坏。`ty.rs` 里那句「让 A4 能报出元数不对」的承诺一并撤掉,
        // 现状是元数错误**不**被单独报告(见 `from_type_expr` 的文档)。
        let d = TypeDiag::synthetic(TypeDiagKind::UnresolvedTypeName {
            name: "DICT[INTEGER]".into(),
        });
        assert!(d.to_error().is_none());
        assert!(d.to_warning().is_none());
        // UndefinedName 同理(parser lint 的地盘)。
        let d = TypeDiag::synthetic(TypeDiagKind::UndefinedName { name: "x".into() });
        assert!(d.to_error().is_none());
    }

    // ---- Step 6:根作用域绑定表(模块契约的输入) ----

    fn declared_of(src: &str) -> Vec<(String, Ty)> {
        let ast = parse(src, "check.wll").expect("fixture must parse");
        check_program_detailed(&ast, &HashMap::new())
            .declared
            .into_iter()
            .map(|b| (b.name, b.ty))
            .collect()
    }

    #[test]
    fn root_bindings_are_reported_and_use_the_annotation_when_present() {
        assert_eq!(
            declared_of("LET(x: INTEGER, 1); LET(s: STRING, \"a\");"),
            vec![
                ("x".to_string(), Ty::Integer),
                ("s".to_string(), Ty::String),
            ]
        );
        // 无注解 → 走推断(字面量仍可知)。
        assert_eq!(declared_of("LET(n, 1);"), vec![("n".into(), Ty::Integer)]);
    }

    #[test]
    fn only_root_scope_bindings_are_reported() {
        // 函数体内的局部变量不是公开面,不能进契约表 —— 只有外层的 `f` 进。
        assert_eq!(
            declared_of("LET(f, FUN(() : INTEGER, LET(local, 1); local));").len(),
            1
        );
        // 顶层 LET 的右值里、函数体内的嵌套绑定同样不进。
        assert!(declared_of("LET(f, FUN((a), LET(inner, a); inner));")
            .iter()
            .all(|(n, _)| n == "f"));
    }

    #[test]
    fn a_named_function_at_the_top_level_lands_in_the_table() {
        // 具名函数形如 `FUN(name(params), body)`,名字绑在**外层**作用域,
        // 所以它是公开面的一部分。
        let src = "LET(f, FUN((a: INTEGER) : INTEGER, a));";
        assert_eq!(
            declared_of(src),
            vec![(
                "f".to_string(),
                Ty::Fun {
                    params: vec![Ty::Integer],
                    ret: Box::new(Ty::Integer),
                }
            )]
        );
    }

    #[test]
    fn rebinding_keeps_the_last_type_at_the_first_position() {
        // 与 TypeEnv 的覆盖语义一致:同名取最后一次,位置保持首次。
        assert_eq!(
            declared_of("LET(x: INTEGER, 1); LET(y, 2); LET(x: STRING, \"a\");"),
            vec![
                ("x".to_string(), Ty::String),
                ("y".to_string(), Ty::Integer),
            ]
        );
    }

    // ---- Step 9 (P1-2 / D-5): 泛型实例化与显式约束 ----

    fn codes_with(src: &str) -> Vec<String> {
        let ast = parse(src, "check.wll").expect("fixture must parse");
        check_program(&ast)
            .iter()
            .map(|d| match d.emitted_code(wlwl_error::Severity::Error) {
                Some(c) => c.as_str().to_string(),
                None => "<uncoded>".to_string(),
            })
            .collect()
    }

    /// 计划书的验收项:**编译期实例化错误**。约束不满足就是那处的类型
    /// 失配,复用既有的 `E0110` / `E0111` —— 本 Step **不新增错误码**。
    #[test]
    fn a_bounded_parameter_rejects_a_non_comparable_argument() {
        let src = "\
LET(max, FUN((a: T: Comparable, b: T: Comparable) : T: Comparable, IF(<(a, b), a, b)));
max(1, TRUE);
";
        assert_eq!(codes_with(src), vec!["E0111"]);
        // 消息里留着约束 —— 报的是**未代入的声明类型**。
        let ast = parse(src, "check.wll").unwrap();
        let msg = check_program(&ast)[0].message();
        assert!(msg.contains("T: Comparable"), "{}", msg);
    }

    #[test]
    fn a_satisfying_argument_passes_the_bound() {
        for (a, b) in [("1", "2"), ("1.5", "2"), ("\"a\"", "\"b\"")] {
            let src = format!(
                "LET(max, FUN((a: T: Comparable, b: T: Comparable) : T: Comparable, IF(<(a, b), a, b))); \
                 max({a}, {b});"
            );
            assert!(
                codes_with(&src).is_empty(),
                "comparable arguments must pass: {a}, {b}"
            );
        }
    }

    /// 变量在返回类型里被**代入** —— 这就是泛型在无量化语法下的精度收益
    /// (无泛型的语言只能落 `DYNAMIC`)。
    #[test]
    fn a_variable_in_the_return_type_is_instantiated_with_the_argument() {
        let src = "\
LET(id, FUN((x: T: Comparable) : T: Comparable, x));
LET(y: INTEGER, id(1));
";
        assert!(codes_with(src).is_empty());
        // 代入后返回类型是 STRING,所以喂 INTEGER 会被抓住。
        let bad = "\
LET(id, FUN((x: T: Comparable) : T: Comparable, x));
LET(y: INTEGER, id(\"s\"));
";
        assert_eq!(codes_with(bad), vec!["E0110"]);
    }

    /// 容器里的约束逐元素生效(计划书说的「`ARRAY[INTEGER]` 与
    /// `ARRAY[STRING]` 误用」那一类)。
    #[test]
    fn a_bounded_variable_inside_a_container_is_checked_per_element() {
        let ok = "\
LET(count, FUN((xs: ARRAY[T: Comparable]) : INTEGER, 0));
count([1, 2, 3]);
";
        {
            let ast = parse(ok, "check.wll").expect("parses");
            let diags = check_program(&ast);
            assert!(
                diags.is_empty(),
                "{:?}",
                diags.iter().map(|d| d.message()).collect::<Vec<_>>()
            );
        }
        let bad = "\
LET(count, FUN((xs: ARRAY[T: Comparable]) : INTEGER, 0));
count([1, TRUE]);
";
        assert_eq!(codes_with(bad), vec!["E0110"]);
    }

    /// 无约束变量接受一切(不报),`Dynamic` 实参也不参与绑定(不误报优先)。
    #[test]
    fn an_unconstrained_variable_and_dynamic_never_produce_diagnostics() {
        for src in [
            "LET(id, FUN((x: T: Comparable) : T: Comparable, x)); LET(y, id(PRINT(1)));",
            "LET(id, FUN((x: T: Comparable) : T: Comparable, x)); LET(y: INTEGER, id(id(1)));",
            "LET(f, FUN((a: ARRAY[T: Comparable]) : INTEGER, 0)); LET(n, f(PRINT([1])));",
        ] {
            assert!(
                codes_with(src).is_empty(),
                "unconstrained / unknown types must stay silent: {src}"
            );
        }
    }

    /// 带泛型标注但用得对的模块**不该**多出诊断(零破坏的静态侧)。
    #[test]
    fn v09_programs_with_generic_annotations_stay_silent() {
        assert!(codes_with(
            "LET(max, FUN((a: T: Comparable, b: T: Comparable) : T: Comparable, a)); max(1, 2);"
        )
        .is_empty());
    }
    /// [REVIEW P0-2] **默认形参**:运行期允许少传,静态层此前一律按
    /// `params.len()` 判元数,于是 `g()` 合法调用被判 `E0111`。修好后
    /// 少传、多传都不报,**真少传**(必填形参没给)仍报。
    ///
    /// 夹具一律用**裸调用语句**而不是 `PRINT(g())`:`PRINT` 属于 A6′
    /// 未结构化的 50 条内建,拿不到签名就整条提前返回 `Dynamic`,
    /// 参数列表根本不会被遍历 —— 包一层会让本测试永远测不到东西。
    #[test]
    fn a_default_parameter_may_be_omitted() {
        // 必填 0 个、至多 1 个。
        assert_eq!(
            codes(r#"LET(g, FUN((name = "hi"), name)); g();"#),
            Vec::<String>::new(),
            "a defaulted parameter must be omittable"
        );
        // 显式给出也在界内。
        assert_eq!(
            codes(r#"LET(g, FUN((name = "hi"), name)); g("bye");"#),
            Vec::<String>::new(),
            "an explicit arg to a defaulted parameter must stay clean"
        );
        // 真的超过上界仍要报。
        assert_eq!(
            codes(r#"LET(g, FUN((name = "hi"), name)); g(1, 2);"#),
            vec!["E0111".to_string()],
            "over-arity must still be caught"
        );
    }

    /// [REVIEW P0-2] **`*rest` 变长尾参**:运行期不设上界,静态层此前
    /// 同样按 `params.len()` 判,于是少传也报 `E0111`。
    #[test]
    fn a_rest_parameter_may_take_any_number_of_arguments() {
        for args in ["f(1)", "f(1, 2, 3, 4)"] {
            let src = format!("LET(f, FUN((a, *rest), a)); {args};");
            let d = codes(&src);
            assert!(d.is_empty(), "`*rest` must accept {args}, got: {d:?}");
        }
        // 必填形参仍要守:`a` 没给。
        assert_eq!(
            codes("LET(f, FUN((a, *rest), a)); f();"),
            vec!["E0111".to_string()],
            "a missing required parameter must still be caught"
        );
    }

    /// [REVIEW P0-2] 对照组:普通形参表的判定与修复前**逐字等价** ——
    /// `(len, len)`,少了报、多了报。这是防止区间判定放宽过头。
    #[test]
    fn plain_parameter_tables_keep_the_exact_arity() {
        assert_eq!(
            codes("LET(f, FUN((a, b), a)); f(1);"),
            vec!["E0111".to_string()],
            "too few args must still be reported"
        );
        assert_eq!(
            codes("LET(f, FUN((a, b), a)); f(1, 2, 3);"),
            vec!["E0111".to_string()],
            "too many args must still be reported"
        );
        assert_eq!(
            codes("LET(f, FUN((a, b), a)); f(1, 2);"),
            Vec::<String>::new(),
            "exactly the declared count must stay clean"
        );
    }

    // ---- v0.10.1 / R10-024 · R10-027 -----------------------------------

    /// [R10-024] 同一个类型变量在两处形参上出现,必须**统一**实例化。
    ///
    /// 修之前两个 `T` 各自独立绑定,`f(1, "s")` 悄悄把 T lub 成
    /// INTEGER|STRING,rc=0 —— 一条静默的类型漏洞。现在第二个实参落不进
    /// 第一次的绑定就报 E0111。
    #[test]
    fn r10_024_a_type_variable_is_unified_across_parameters() {
        // 混类型实参 → 必须报错。
        assert_eq!(
            codes(r#"LET(f, FUN((a: T: Comparable, b: T: Comparable) : INTEGER, 0)); f(1, "s");"#),
            vec!["E0111".to_string()],
            "one type variable must not bind to two different types"
        );
        // 同类型实参 → 必须干净(别把「统一」做成「一律拒绝」)。
        assert_eq!(
            codes(r#"LET(f, FUN((a: T: Comparable, b: T: Comparable) : INTEGER, 0)); f(1, 2);"#),
            Vec::<String>::new(),
            "matching arguments must still unify cleanly"
        );
    }

    /// [R10-024] 独立变量不受影响 —— 对照组,守住上面那条不是「一刀切」。
    #[test]
    fn r10_024_distinct_type_variables_stay_independent() {
        assert_eq!(
            codes(r#"LET(f, FUN((a: T: Comparable, b: U: Comparable) : INTEGER, 0)); f(1, "s");"#),
            Vec::<String>::new(),
            "two *different* variables must each bind to their own argument"
        );
    }

    /// [R10-027] 给基类型加约束,不允许把它变成通配符类型变量。
    ///
    /// `INTEGER: Comparable` 之前落进 `Ty::Var{name:"INTEGER"}` —— 一个谁
    /// 都能绑的类型变量,于是 `LET(x: INTEGER: Comparable, "s")` rc=0。
    /// 约束是废话,应当被丢弃,类型仍然是 INTEGER。
    #[test]
    fn r10_027_a_constraint_on_a_base_type_does_not_make_it_a_variable() {
        // 每个基类型配一个**明确不符**的值 —— 配相符的值证明不了任何事
        // (`STRING: Comparable` 赋 `"s"` 本来就该过)。
        for (base, wrong) in [
            ("INTEGER", "\"s\""),
            ("STRING", "1"),
            ("BOOLEAN", "1"),
            ("FLOAT", "\"s\""),
        ] {
            assert_eq!(
                codes(&format!(r#"LET(x: {base}: Comparable, {wrong});"#)),
                vec!["E0110".to_string()],
                "{base}: Comparable must stay the concrete base type, not a wildcard"
            );
        }
    }

    /// [R10-086] 注解与推断类型冲突时,一条 E0110 **不能**掩盖下游的错配。
    ///
    /// 旧实现无条件按**注解**绑定,所以
    /// `LET(max: INTEGER, FUN((a: INTEGER, b: INTEGER) : INTEGER, …))`
    /// 报完 E0110 之后,`max` 在作用域里是个假的 INTEGER;后面
    /// `max("a", "b")` 的调用检查拿 INTEGER 当被调方,发不出 E0111 ——
    /// 实测整份文件只有一条 E0110,三处真实错配里两处沉默。
    ///
    /// 绑定改为取**实际**类型之后,三个码一起出现。
    #[test]
    fn r10_086_an_annotation_mismatch_does_not_mask_downstream_errors() {
        let src = r#"
LET(max: INTEGER, FUN((a: INTEGER, b: INTEGER) : INTEGER, IF(<(a, b), a, b)));
LET(wrong: STRING, max("a", "b"));
max(1, "b");
"#;
        let mut got = codes(src);
        got.sort();
        got.dedup();
        assert_eq!(
            got,
            vec!["E0110".to_string(), "E0111".to_string()],
            "the E0110 must not swallow the call-argument mismatches"
        );
    }

    /// [R10-086] 对照组:注解**相符**时绑定不变,行为与之前完全一致。
    #[test]
    fn r10_086_a_matching_annotation_keeps_binding_the_declared_type() {
        // 符的时候绑定取声明类型,一切照旧。
        assert_eq!(
            codes("LET(x: INTEGER, 1); PRINT(x);"),
            Vec::<String>::new(),
            "a clean annotated binding must stay clean"
        );
        // 声明类型仍然被下推给值侧:注解是 STRING,喂进去的 INTEGER 字面量
        // 会被按期望定型,于是不报。
        assert_eq!(
            codes("LET(s: STRING, \"hi\"); PRINT(s);"),
            Vec::<String>::new(),
            "a matching annotation must still type the value from the declaration"
        );
        // 真正失配时照旧报 E0110(这条走的是 `require` 原本就报的那条分支,
        // 与 R10-086 改的分支互为对照)。
        assert_eq!(
            codes("LET(x: INTEGER, \"s\");"),
            vec!["E0110".to_string()],
            "a genuine annotation mismatch must still be reported"
        );
    }

    /// [R10-027] 对照:真正的类型变量仍然可绑。
    #[test]
    fn r10_027_a_real_type_variable_still_binds() {
        assert_eq!(
            codes("LET(f, FUN((a: T: Comparable) : INTEGER, 0)); f(1);"),
            Vec::<String>::new(),
            "T: Comparable must still accept a satisfying argument"
        );
        assert_eq!(
            codes("LET(f, FUN((a: T: Comparable) : INTEGER, 0)); f(\"s\");"),
            Vec::<String>::new(),
            "STRING satisfies Comparable"
        );
    }
}

/// [W-32 / G-2] 两条静态并发规则的单元测试。
///
/// ⚠ 这里同时是**反向守卫**:每条「不报」的用例都在钉「不误报」——
/// 静态层的第一纪律是「不误报优先」(见本文件模块文档)。
#[cfg(test)]
mod concurrency_tests {
    use super::*;
    use wlwl_error::{ErrorCode, Severity};
    use wlwl_parser::parse;

    fn findings(src: &str) -> ConcurrencyFindings {
        let ast = parse(src, "t.wll").expect("fixture must parse");
        check_concurrency_contract(&ast)
    }

    /// 规则 ① 报出来的成员名(按诊断顺序)。
    fn members(f: &ConcurrencyFindings) -> Vec<String> {
        f.diags
            .iter()
            .filter_map(|d| match &d.kind {
                TypeDiagKind::HostSuspendOutsideTask { member } => Some(member.clone()),
                _ => None,
            })
            .collect()
    }

    fn notice_names(f: &ConcurrencyFindings) -> Vec<&'static str> {
        f.notices.iter().map(|n| n.name).collect()
    }

    // ── 规则 ① ──────────────────────────────────────────────────────

    /// 嵌套闭包里的宿主挂起点成员 ⇒ 一条 `E0014`。
    #[test]
    fn rule1_flags_a_suspend_member_in_a_nested_closure() {
        let f = findings(concat!(
            "IMPORT(\"wlwl:std.net\", [\"TCP_RECV\"]);\n",
            "SCOPE(FUN(() ,\n",
            "  SPAWN(FUN(() ,\n",
            "    LET(inner, FUN((c), (TCP_RECV(c, 100, 1000))));\n",
            "    inner(0)\n",
            "  ))\n",
            "));",
        ));
        assert_eq!(members(&f), vec!["TCP_RECV".to_string()]);
        // ⚠ 码必须是**既有**的 `E0014` —— 不新增诊断码。
        let d = f.diags[0]
            .to_diagnostic(Severity::Error)
            .expect("E0014 is emitted");
        assert_eq!(d.code, ErrorCode::E0014);
        assert!(
            d.message.contains("TCP_RECV") && d.message.contains("used outside a task body"),
            "the message must name the member: {}",
            d.message
        );
    }

    /// 任务体**自己的顶层语句** ⇒ 合法。
    #[test]
    fn rule1_accepts_a_suspend_member_in_the_task_body_itself() {
        let f = findings(concat!(
            "IMPORT(\"wlwl:std.net\", [\"TCP_RECV\"]);\n",
            "SCOPE(FUN(() , SPAWN(FUN(() , TCP_RECV(0, 100, 1000)))));",
        ));
        assert!(f.diags.is_empty(), "{:?}", members(&f));
    }

    /// 模块顶层 ⇒ **不动**(运行期由「挂起信号逃到顶层」那条既有通路处理)。
    #[test]
    fn rule1_stays_quiet_at_the_module_top_level() {
        let f = findings(concat!(
            "IMPORT(\"wlwl:std.net\", [\"TCP_RECV\"]);\n",
            "TCP_RECV(0, 100, 1000);",
        ));
        assert!(f.diags.is_empty(), "{:?}", members(&f));
    }

    /// 任务体里调一个**辅助函数** ⇒ 那个函数体是「深一层」⇒ 报。
    #[test]
    fn rule1_flags_a_suspend_member_in_a_helper_called_from_a_task() {
        let f = findings(concat!(
            "IMPORT(\"wlwl:std.net\", [\"TCP_RECV\"]);\n",
            "LET(helper, FUN((c), (TCP_RECV(c, 100, 1000))));\n",
            "SCOPE(FUN(() , SPAWN(FUN(() , helper(0)))));",
        ));
        assert_eq!(members(&f), vec!["TCP_RECV".to_string()]);
    }

    /// **不等**的 `TCP_*` 成员(监听必须在顶层)⇒ 不报。
    #[test]
    fn rule1_ignores_the_non_suspending_tcp_family() {
        let f = findings(concat!(
            "IMPORT(\"wlwl:std.net\", [\"TCP_LISTEN\", \"TCP_SEND\", \"TCP_CLOSE\"]);\n",
            "SCOPE(FUN(() , SPAWN(FUN(() ,\n",
            "  LET(f, FUN(() , (TCP_LISTEN(\"127.0.0.1\", 0); TCP_SEND(0, \"x\"); TCP_CLOSE(0))));\n",
            "  f()\n",
            "))));",
        ));
        assert!(f.diags.is_empty(), "{:?}", members(&f));
    }

    /// 用户自己绑定了同名 ⇒ 那不是标准库成员 ⇒ 不报。
    #[test]
    fn rule1_ignores_a_user_defined_binding_with_the_same_name() {
        let f = findings(concat!(
            "LET(TCP_RECV, FUN((c), (c)));\n",
            "SCOPE(FUN(() , SPAWN(FUN(() ,\n",
            "  LET(f, FUN(() , (TCP_RECV(0, 100, 1000))));\n",
            "  f()\n",
            "))));",
        ));
        assert!(f.diags.is_empty(), "{:?}", members(&f));
    }

    /// **气泡内**的 `SLEEP_ASYNC` **不是**挂起点成员 ⇒ 不报。
    #[test]
    fn rule1_honours_the_clock_bubble_exemption() {
        let f = findings(concat!(
            "IMPORT(\"wlwl:std.time\", [\"TEST_BUBBLE\", \"SLEEP_ASYNC\"]);\n",
            "SCOPE(FUN(() , SPAWN(FUN(() ,\n",
            "  LET(f, FUN(() , (SLEEP_ASYNC(1))));\n",
            "  TEST_BUBBLE(f)\n",
            "))));",
        ));
        assert!(f.diags.is_empty(), "{:?}", members(&f));
    }

    /// 气泡**外**的 `SLEEP_ASYNC` 仍然是挂起点成员 ⇒ 报。
    #[test]
    fn rule1_reports_sleep_async_outside_a_bubble() {
        let f = findings(concat!(
            "IMPORT(\"wlwl:std.time\", [\"SLEEP_ASYNC\"]);\n",
            "SCOPE(FUN(() , SPAWN(FUN(() ,\n",
            "  LET(f, FUN(() , (SLEEP_ASYNC(1))));\n",
            "  f()\n",
            "))));",
        ));
        assert_eq!(members(&f), vec!["SLEEP_ASYNC".to_string()]);
    }

    // ── 规则 ② ──────────────────────────────────────────────────────

    /// 两个任务共用一个模块顶层的可变绑定 ⇒ 提示。
    #[test]
    fn rule2_flags_a_cell_shared_by_two_tasks() {
        let f = findings(concat!(
            "LET MUT(counter, 0);\n",
            "SCOPE(FUN(() ,\n",
            "  LET(t1, SPAWN(FUN(() , SET(counter, +(counter, 1)))));\n",
            "  LET(t2, SPAWN(FUN(() , SET(counter, +(counter, 1)))))\n",
            "));",
        ));
        assert_eq!(notice_names(&f), vec![SHARED_MUTABLE_BINDING]);
        assert!(
            f.notices[0].message.contains("counter"),
            "the message must name the cell: {}",
            f.notices[0].message
        );
    }

    /// 只有**一个**任务碰它 ⇒ 不是「跨任务共享」⇒ 不提示。
    #[test]
    fn rule2_stays_quiet_when_only_one_task_touches_the_cell() {
        let f = findings(concat!(
            "LET MUT(counter, 0);\n",
            "SCOPE(FUN(() ,\n",
            "  LET(t1, SPAWN(FUN(() , SET(counter, +(counter, 1)))))\n",
            "));",
        ));
        assert!(f.notices.is_empty());
    }

    /// 同一个闭包被 spawn 两次 ⇒ **两个任务** ⇒ 提示。
    #[test]
    fn rule2_counts_two_spawns_of_the_same_closure_as_two_tasks() {
        let f = findings(concat!(
            "LET MUT(counter, 0);\n",
            "LET(worker, FUN(() , SET(counter, +(counter, 1))));\n",
            "SCOPE(FUN(() ,\n",
            "  LET(t1, SPAWN(worker));\n",
            "  LET(t2, SPAWN(worker))\n",
            "));",
        ));
        assert_eq!(notice_names(&f), vec![SHARED_MUTABLE_BINDING]);
    }

    /// 任务**自己**声明的可变绑定 ⇒ 不是模块顶层的 cell ⇒ 不提示。
    #[test]
    fn rule2_ignores_cells_that_are_not_module_level() {
        let f = findings(concat!(
            "SCOPE(FUN(() ,\n",
            "  LET MUT(a, 0);\n",
            "  LET MUT(b, 0);\n",
            "  LET(t1, SPAWN(FUN(() , SET(a, 1))));\n",
            "  LET(t2, SPAWN(FUN(() , SET(b, 1))))\n",
            "));",
        ));
        assert!(f.notices.is_empty());
    }

    /// 任务体**自己**绑了同名 ⇒ 遮蔽 ⇒ 不算共享。
    #[test]
    fn rule2_ignores_a_cell_shadowed_inside_the_task() {
        let f = findings(concat!(
            "LET MUT(counter, 0);\n",
            "SCOPE(FUN(() ,\n",
            "  LET(t1, SPAWN(FUN(() , LET MUT(counter, 0); SET(counter, 1))));\n",
            "  LET(t2, SPAWN(FUN(() , LET MUT(counter, 0); SET(counter, 1))))\n",
            "));",
        ));
        assert!(f.notices.is_empty());
    }

    // ── 干净程序 ────────────────────────────────────────────────────

    /// 干净程序 ⇒ 两条规则都静默(守住「不误报优先」)。
    #[test]
    fn a_clean_concurrent_program_produces_no_findings() {
        let f = findings(concat!(
            "IMPORT(\"wlwl:std.net\", [\"TCP_LISTEN\", \"TCP_RECV\"]);\n",
            "LET(l, TCP_LISTEN(\"127.0.0.1\", 0));\n",
            "SCOPE(FUN(() , SPAWN(FUN(() , TCP_RECV(l, 100, 1000)))));",
        ));
        assert!(f.diags.is_empty(), "{:?}", members(&f));
        assert!(f.notices.is_empty());
    }
}
