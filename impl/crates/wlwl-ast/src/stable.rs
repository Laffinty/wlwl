//! Stable AST node IDs + content hashes (spec v0.4 §16.4.1, Phase E3).
//!
//! For AI multi-round editing the AST is exposed as a tree where every
//! node carries:
//!
//! - `node_id`: a stable *semantic path* that does NOT depend on line
//!   numbers, so it survives reformatting and line shifts.
//! - `parent_id`: the parent's `node_id`.
//! - `kind`: the `Expr` variant name (`"Call"`, `"Let"`, ...).
//! - `span`: the node's source span (for locating the node today).
//! - `hash`: SHA-256 (`sha256:<hex>`) over the span-stripped serde
//!   serialization of the subtree; any content change changes the
//!   hash, which is what concurrent-edit conflict detection needs.
//!
//! `node_id` scheme: `{module}:fn:{fn}/body/{label}:{sibling}`...
//! - `module`: the module name the AST was parsed from (the CLI uses
//!   the source file path).
//! - `fn`: innermost enclosing named function; `<anon>` for anonymous
//!   `FUN` literals; `<top>` outside any function.
//! - path segments: role labels (`cond`, `then`, `value`, `arg`,
//!   `stmt`, ...) plus the sibling ordinal, purely structural.
//!
//! Patterns (destructuring / MATCH) are not `Expr` nodes; the `Expr`
//! payloads they contain (e.g. dict-pattern keys) are still visited
//! as children.
//!
//! ## SR-024 —— 自底向上复用子结果
//!
//! **修复前**:每个节点各自把**整棵子树** `serde_json::to_value` 一次、
//! `strip_spans` 重扫一次、`to_string` 一次、SHA-256 一次 ⇒ 同一份字节被
//! 反复序列化 / 反复重扫,总工作量 O(n·d)(深度 d 的树,`d = Θ(n)` 时就是
//! O(n²))。
//!
//! **修复后**:整棵树的**值树只建一次**;每个节点只序列化**自己那部分**
//! (子节点的槽位临时换成占位串),子节点的规范化文本**自底向上复用**
//! (片段共享,不复制)⇒ 序列化 / 重扫工作量降到 O(n)。
//!
//! ⚠ **摘要字节一个都没变**:`hash` 覆盖整棵子树(改任何后代都改摘要)是
//! **既有语义**,也是 `wlwl ast` 以 `ast_schema_version "0.4.0"` 对外发布的
//! 可观察行为 ⇒ 每个节点的 SHA-256 输入仍是整棵子树的规范化 JSON,摘要
//! 字节总量仍是 O(n·d) —— **那是语义决定的固有下界,不是本次缺陷**。
//! 本次消掉的是「同一份字节被反复序列化 / 反复重扫」的那一份。
//! 字节不变由 `tests/stable_byte_identity.rs` 守卫(修复前抓的基线)。

use std::cell::Cell;
use std::rc::Rc;

use serde::Serialize;
use serde_json::Value;

use crate::{Expr, Pattern, Span};

/// [SR-024] `stable_tree` 的**确定性工作量计数**(线程局部)。
///
/// ⚠ **线程局部,不是 `static`**(同 `wlwl_value` 的 `ValueWorkCounters`
/// 体例)——`cargo test` 的用例**并行**跑,全局计数会被别的用例搅浑 ⇒
/// 每个用例只看见自己那次运行的工作量。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StableWorkCounters {
    /// 值树节点被**重扫**的次数 —— 计量点在 `strip_spans` 原语内部。
    ///
    /// 修复前:每个节点各扫一遍自己的整棵子树 ⇒ O(n·d)。
    /// 修复后:整棵树只扫一遍 ⇒ O(n)。
    pub value_nodes_scanned: u64,
    /// 规范化 JSON 文本被**物化**的字节数 —— 计量点在 `canonical_text`
    /// 原语内部。
    ///
    /// 修复前:每个节点各物化一遍整棵子树的文本 ⇒ O(n·d) 字节。
    /// 修复后:每个节点只物化**自己那部分**(子节点的片段共享,不复制)⇒ O(n) 字节。
    pub canonical_bytes_serialized: u64,
    /// 喂进 SHA-256 的字节数 —— 计量点在 `hash_canon` 原语内部。
    ///
    /// ⚠ **修复前后相同**:节点的摘要覆盖整棵子树 ⇒ 摘要输入字节总量
    /// O(n·d)(**子树摘要语义决定的固有下界**,不是本次缺陷)。
    pub hashed_bytes: u64,
    /// 产出的稳定树节点数 —— 计量点在 `build_node` 内部。
    pub nodes_built: u64,
}

thread_local! {
    static STABLE_WORK: Cell<StableWorkCounters> = Cell::new(StableWorkCounters::default());
}

/// 读**当前线程**的稳定性树工作量计数。**只给测试与基准读**(同
/// `wlwl_value::value_work_counters` 的体例:不做运行时警告 —— 警告通道
/// 无人排空,走它等于静默丢弃)。
pub fn stable_work_counters() -> StableWorkCounters {
    STABLE_WORK.with(|c| c.get())
}

/// 清零**当前线程**的稳定性树工作量计数。**只给测试与基准读**。
pub fn reset_stable_work_counters() {
    STABLE_WORK.with(|c| c.set(StableWorkCounters::default()));
}

/// 累加当前线程的工作量计数。
fn add_stable_work(f: impl FnOnce(&mut StableWorkCounters)) {
    STABLE_WORK.with(|c| {
        let mut w = c.get();
        f(&mut w);
        c.set(w);
    });
}

/// A serialized AST node with stable identity (§16.4.1 example shape:
/// `node_id` / `parent_id` / `kind` / `span` / `hash` / children).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StableNode {
    pub node_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub kind: String,
    pub span: Span,
    /// `"sha256:<hex>"` over the span-stripped subtree JSON.
    pub hash: String,
    pub children: Vec<StableNode>,
}

/// Build the stable-ID tree for a parsed program.
///
/// `module` is the module name (the CLI passes the source file path).
pub fn stable_tree(root: &Expr, module: &str) -> StableNode {
    // 整棵树的**值树只建一次**(修复前是每个节点各建一次)。
    let mut value = serde_json::to_value(root).expect("Expr is always serializable");
    strip_spans(&mut value);

    // 占位前缀:整棵树文本里**不存在**的串 ⇒ 每个模板里它恰好出现一次
    // (子节点槽位上的那一次),切分模板时不会有歧义。
    let whole = canonical_text(&value);
    let prefix = pick_marker_prefix(&whole);

    let path = format!("{}:fn:<top>/body", module);
    let (node, canon) = build_node(root, &mut value, None, &path, &prefix);
    debug_assert_eq!(
        canon_to_string(&canon),
        whole,
        "root canonical text must equal the whole span-stripped tree text"
    );
    node
}

/// One direct `Expr` child edge.
struct Edge<'a> {
    label: &'static str,
    expr: &'a Expr,
    /// `Some(fun_name)` when the edge crosses a `FUN` body boundary:
    /// the child's path embeds a `fn:{name}` segment (`<anon>` for
    /// anonymous `FUN` literals), so descendants are addressable as
    /// `.../fn:NAME/body:N/...`.
    fn_segment: Option<String>,
    /// 该子节点在**值树**里的位置(serde 序列化出来的 JSON 形状)。
    ///
    /// ⚠ 这条路径必须与 `Expr` 的 `Serialize` 派生形状一一对应(变体名 +
    /// 字段名)。路径错 ⇒ [`navigate`] 直接 panic(键不存在),不会静默
    /// 算出别的哈希。
    value_path: Vec<VSeg>,
}

/// 值树里的一段路径:对象键 / 数组下标。
#[derive(Debug)]
enum VSeg {
    Key(&'static str),
    Idx(usize),
}

fn vkey(k: &'static str) -> VSeg {
    VSeg::Key(k)
}

fn vidx(i: usize) -> VSeg {
    VSeg::Idx(i)
}

fn edge<'a>(label: &'static str, e: &'a Expr, value_path: Vec<VSeg>) -> Edge<'a> {
    Edge {
        label,
        expr: e,
        fn_segment: None,
        value_path,
    }
}

fn fun_body_edge<'a>(name: &Option<String>, body: &'a Expr) -> Edge<'a> {
    Edge {
        label: "body",
        expr: body,
        fn_segment: Some(name.clone().unwrap_or_else(|| "<anon>".to_string())),
        value_path: vec![vkey("Fun"), vkey("body")],
    }
}

/// Enumerate the direct `Expr` children of a node, in source order.
///
/// 每条边同时给出**子节点在值树里的路径** —— 顺序与路径必须同一条边
/// 一起给(单一事实来源),否则拼装时的占位串会跟错子树。
fn child_edges(e: &Expr) -> Vec<Edge<'_>> {
    match e {
        Expr::Literal(_, _) | Expr::Var(_, _) | Expr::Break { .. } | Expr::Continue { .. } => {
            Vec::new()
        }
        Expr::Call { args, .. } => args
            .iter()
            .enumerate()
            .map(|(i, a)| edge("arg", a, vec![vkey("Call"), vkey("args"), vidx(i)]))
            .collect(),
        Expr::Block { exprs, .. } => exprs
            .iter()
            .enumerate()
            .map(|(i, s)| edge("stmt", s, vec![vkey("Block"), vkey("exprs"), vidx(i)]))
            .collect(),
        Expr::Array { items, .. } => items
            .iter()
            .enumerate()
            .map(|(i, it)| edge("item", it, vec![vkey("Array"), vkey("items"), vidx(i)]))
            .collect(),
        Expr::Dict { entries, .. } => {
            let mut out = Vec::new();
            for (i, (k, v)) in entries.iter().enumerate() {
                out.push(edge(
                    "dict-key",
                    k,
                    vec![vkey("Dict"), vkey("entries"), vidx(i), vidx(0)],
                ));
                out.push(edge(
                    "dict-value",
                    v,
                    vec![vkey("Dict"), vkey("entries"), vidx(i), vidx(1)],
                ));
            }
            out
        }
        Expr::Let { value, .. } => vec![edge("value", value, vec![vkey("Let"), vkey("value")])],
        Expr::LetPattern { pattern, value, .. } => {
            let mut out = vec![edge(
                "value",
                value,
                vec![vkey("LetPattern"), vkey("value")],
            )];
            if let Pattern::Dict(entries, _) = pattern.as_ref() {
                for (i, (k, _)) in entries.iter().enumerate() {
                    out.push(edge(
                        "pattern-key",
                        k,
                        vec![
                            vkey("LetPattern"),
                            vkey("pattern"),
                            vkey("Dict"),
                            vidx(0),
                            vidx(i),
                            vidx(0),
                        ],
                    ));
                }
            }
            out
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let mut out = vec![
                edge("cond", cond, vec![vkey("If"), vkey("cond")]),
                edge("then", then_branch, vec![vkey("If"), vkey("then_branch")]),
            ];
            if let Some(el) = else_branch {
                out.push(edge("else", el, vec![vkey("If"), vkey("else_branch")]));
            }
            out
        }
        Expr::While { cond, body, .. } => vec![
            edge("cond", cond, vec![vkey("While"), vkey("cond")]),
            edge("body", body, vec![vkey("While"), vkey("body")]),
        ],
        Expr::For { iter, body, .. } => vec![
            edge("iter", iter, vec![vkey("For"), vkey("iter")]),
            edge("body", body, vec![vkey("For"), vkey("body")]),
        ],
        Expr::Return { value, .. } => match value {
            Some(v) => vec![edge("value", v, vec![vkey("Return"), vkey("value")])],
            None => Vec::new(),
        },
        Expr::Fun {
            name, params, body, ..
        } => {
            let mut out = Vec::new();
            for (i, p) in params.iter().enumerate() {
                if let Some(d) = &p.default_expr {
                    out.push(edge(
                        "param-default",
                        d,
                        vec![vkey("Fun"), vkey("params"), vidx(i), vkey("default_expr")],
                    ));
                }
            }
            out.push(fun_body_edge(name, body));
            out
        }
        Expr::Ok { value, .. } => vec![edge("value", value, vec![vkey("Ok"), vkey("value")])],
        Expr::Err { value, .. } => vec![edge("value", value, vec![vkey("Err"), vkey("value")])],
        Expr::Panic { value, .. } => {
            vec![edge("value", value, vec![vkey("Panic"), vkey("value")])]
        }
        Expr::Try { value, .. } => vec![edge("value", value, vec![vkey("Try"), vkey("value")])],
        Expr::IsOk { value, .. } => {
            vec![edge("value", value, vec![vkey("IsOk"), vkey("value")])]
        }
        Expr::IsErr { value, .. } => {
            vec![edge("value", value, vec![vkey("IsErr"), vkey("value")])]
        }
        Expr::OrDie { value, default, .. } => vec![
            edge("value", value, vec![vkey("OrDie"), vkey("value")]),
            edge("default", default, vec![vkey("OrDie"), vkey("default")]),
        ],
        Expr::Match {
            value,
            clauses,
            default,
            ..
        } => {
            let mut out = vec![edge("value", value, vec![vkey("Match"), vkey("value")])];
            for (i, c) in clauses.iter().enumerate() {
                out.push(edge(
                    "clause-body",
                    &c.body,
                    vec![vkey("Match"), vkey("clauses"), vidx(i), vkey("body")],
                ));
                if let Pattern::Dict(entries, _) = &c.pattern {
                    for (j, (k, _)) in entries.iter().enumerate() {
                        out.push(edge(
                            "pattern-key",
                            k,
                            vec![
                                vkey("Match"),
                                vkey("clauses"),
                                vidx(i),
                                vkey("pattern"),
                                vkey("Dict"),
                                vidx(0),
                                vidx(j),
                                vidx(0),
                            ],
                        ));
                    }
                }
            }
            out.push(edge(
                "default",
                default,
                vec![vkey("Match"), vkey("default")],
            ));
            out
        }
        // Module-header declarations carry no child expressions: the
        // name lists are plain strings (same as Import / Export).
        Expr::Import { .. } | Expr::Export { .. } | Expr::Sealed { .. } => Vec::new(),
    }
}

fn kind_of(e: &Expr) -> &'static str {
    match e {
        Expr::Literal(_, _) => "Literal",
        Expr::Var(_, _) => "Var",
        Expr::Call { .. } => "Call",
        Expr::Block { .. } => "Block",
        Expr::Array { .. } => "Array",
        Expr::Dict { .. } => "Dict",
        Expr::Let { .. } => "Let",
        Expr::LetPattern { .. } => "LetPattern",
        Expr::If { .. } => "If",
        Expr::While { .. } => "While",
        Expr::For { .. } => "For",
        Expr::Return { .. } => "Return",
        Expr::Break { .. } => "Break",
        Expr::Continue { .. } => "Continue",
        Expr::Fun { .. } => "Fun",
        Expr::Ok { .. } => "Ok",
        Expr::Err { .. } => "Err",
        Expr::Panic { .. } => "Panic",
        Expr::Try { .. } => "Try",
        Expr::IsOk { .. } => "IsOk",
        Expr::IsErr { .. } => "IsErr",
        Expr::OrDie { .. } => "OrDie",
        Expr::Match { .. } => "Match",
        Expr::Import { .. } => "Import",
        Expr::Export { .. } => "Export",
        Expr::Sealed { .. } => "Sealed",
    }
}

/// 一个节点的规范化 JSON 文本 —— **片段序列**。
///
/// 子节点的片段**共享**(`Rc`)而不是复制 ⇒ 整棵树的规范化文本只存一份,
/// 父节点拼装时不会把子树的字节再拷一遍。
struct Canon {
    segs: Vec<CanonSeg>,
}

enum CanonSeg {
    /// 本节点自己的那部分文本(子节点槽位处的占位串已被切掉)。
    Text(String),
    /// 子节点的规范化文本(共享,不复制)。
    Sub(Rc<Canon>),
}

/// Recursively build one node. `path` IS the node's id (the parent's
/// id plus this node's segment); children extend it.
///
/// `v` 是该节点在**整棵树的值树**里的槽位(可写):子节点用自己的槽位
/// 递归,算完把那个槽位换成占位串 —— 父节点因此只需要序列化**自己那部分**。
fn build_node(
    e: &Expr,
    v: &mut Value,
    parent_id: Option<String>,
    path: &str,
    prefix: &str,
) -> (StableNode, Rc<Canon>) {
    let mut children = Vec::new();
    let mut markers: Vec<(String, Rc<Canon>)> = Vec::new();

    for (sibling, fe) in child_edges(e).into_iter().enumerate() {
        let child_path = match &fe.fn_segment {
            // FUN body: embed the enclosing-function segment. The full
            // structural prefix is preserved, so same-named functions
            // in different scopes never collide.
            Some(name) => format!("{}/fn:{}/body:{}", path, name, sibling),
            None => format!("{}/{}:{}", path, fe.label, sibling),
        };
        let marker = format!("{}C{}", prefix, sibling);
        let (child, canon) = {
            let slot = navigate(v, &fe.value_path);
            let built = build_node(
                fe.expr,
                &mut *slot,
                Some(path.to_string()),
                &child_path,
                prefix,
            );
            // 子节点算完 ⇒ 它的槽位整体换成占位串(父节点只序列化自己那部分)。
            *slot = Value::String(marker.clone());
            built
        };
        children.push(child);
        markers.push((marker, canon));
    }

    let template = canonical_text(v);
    let canon = Rc::new(split_canon(&template, prefix, &markers));
    let hash = hash_canon(&canon);
    add_stable_work(|w| w.nodes_built += 1);

    (
        StableNode {
            node_id: path.to_string(),
            parent_id,
            kind: kind_of(e).to_string(),
            span: e.span().clone(),
            hash,
            children,
        },
        canon,
    )
}

/// 顺着路径走到值树里的子节点槽位。路径错 ⇒ 直接 panic(键/下标不存在)。
fn navigate<'a>(v: &'a mut Value, path: &[VSeg]) -> &'a mut Value {
    let mut cur = v;
    for (step, seg) in path.iter().enumerate() {
        cur = match seg {
            VSeg::Key(k) => cur.get_mut(*k).unwrap_or_else(|| {
                panic!(
                    "serde shape: object key {k:?} must exist (path so far: {:?})",
                    &path[..=step]
                )
            }),
            VSeg::Idx(i) => cur.get_mut(*i).unwrap_or_else(|| {
                panic!(
                    "serde shape: array index {i} must exist (path so far: {:?})",
                    &path[..=step]
                )
            }),
        };
    }
    cur
}

/// 规范化 JSON 文本 —— 计量点(`canonical_bytes_serialized`)。
fn canonical_text(v: &Value) -> String {
    let text = serde_json::to_string(v).expect("Value re-serialization");
    add_stable_work(|w| w.canonical_bytes_serialized += text.len() as u64);
    text
}

/// 把模板按占位串切开 ⇒ 片段序列(占位处放子节点的规范化文本)。
///
/// 占位串形如 `"<prefix>C<下标>"`;前缀在整棵树文本里不存在 ⇒ 模板里
/// 出现的 `<prefix>C` **只可能是占位串** ⇒ 一次扫描即可全部定位
/// (每个占位符各扫一遍全串是平方的,宽树上会炸)。
fn split_canon(template: &str, prefix: &str, markers: &[(String, Rc<Canon>)]) -> Canon {
    if markers.is_empty() {
        return Canon {
            segs: vec![CanonSeg::Text(template.to_string())],
        };
    }
    let needle = format!("\"{prefix}C");
    let mut hits: Vec<(usize, usize, usize)> = Vec::with_capacity(markers.len());
    let mut from = 0usize;
    while let Some(rel) = template[from..].find(needle.as_str()) {
        let start = from + rel;
        let digits_at = start + needle.len();
        let close = template[digits_at..]
            .find('"')
            .map(|p| digits_at + p)
            .expect("child marker must be closed");
        let idx: usize = template[digits_at..close]
            .parse()
            .expect("child marker index must be numeric");
        hits.push((start, close - start + 1, idx));
        from = close + 1;
    }
    debug_assert_eq!(
        hits.len(),
        markers.len(),
        "every child marker must appear once"
    );

    // 模板里占位串的先后 = JSON 里的先后(与子节点顺序**无关**)。
    hits.sort_unstable_by_key(|h| h.0);

    let mut segs = Vec::with_capacity(hits.len() * 2 + 1);
    let mut cursor = 0usize;
    for (pos, len, i) in hits {
        if pos > cursor {
            segs.push(CanonSeg::Text(template[cursor..pos].to_string()));
        }
        segs.push(CanonSeg::Sub(markers[i].1.clone()));
        cursor = pos + len;
    }
    if cursor < template.len() {
        segs.push(CanonSeg::Text(template[cursor..].to_string()));
    }
    Canon { segs }
}

/// 节点的 SHA-256 —— 计量点(`hashed_bytes`)。
///
/// 摘要输入 = 该节点**整棵子树**的规范化文本(既有语义):子节点的片段
/// 共享 ⇒ 这里只**喂**一遍,不再物化整棵子树的文本。
fn hash_canon(c: &Canon) -> String {
    let mut h = crate::sha256::Sha256::new();
    let mut bytes = 0u64;
    feed_canon(&mut h, c, &mut bytes);
    add_stable_work(|w| w.hashed_bytes += bytes);
    format!("sha256:{}", crate::sha256::hex(&h.finalize()))
}

fn feed_canon(h: &mut crate::sha256::Sha256, c: &Canon, bytes: &mut u64) {
    for seg in &c.segs {
        match seg {
            CanonSeg::Text(t) => {
                *bytes += t.len() as u64;
                h.update(t.as_bytes());
            }
            CanonSeg::Sub(sub) => feed_canon(h, sub, bytes),
        }
    }
}

/// 把片段序列拍平成完整文本(仅供 `debug_assert` 与测试使用)。
fn canon_to_string(c: &Canon) -> String {
    let mut out = String::new();
    fn walk(c: &Canon, out: &mut String) {
        for seg in &c.segs {
            match seg {
                CanonSeg::Text(t) => out.push_str(t),
                CanonSeg::Sub(sub) => walk(sub, out),
            }
        }
    }
    walk(c, &mut out);
    out
}

/// 选一个**整棵树文本里不存在**的占位前缀。
fn pick_marker_prefix(whole: &str) -> String {
    let base = "WLWLCHILDMARK";
    let mut n = 0u32;
    loop {
        let candidate = if n == 0 {
            base.to_string()
        } else {
            format!("{base}{n}")
        };
        if !whole.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Remove span payloads so the hash reflects content, not layout:
/// spans appear under the named key `span` and as positional enum
/// payloads with the 5-key shape.
///
/// 计量点(`value_nodes_scanned`):修复前每个节点各扫一遍自己的整棵子树。
fn strip_spans(v: &mut Value) {
    add_stable_work(|w| w.value_nodes_scanned += 1);
    match v {
        Value::Object(map) => {
            if map.len() == 5
                && map.contains_key("file")
                && map.contains_key("line_start")
                && map.contains_key("col_start")
                && map.contains_key("line_end")
                && map.contains_key("col_end")
            {
                *v = Value::Null;
                return;
            }
            map.remove("span");
            for (_, child) in map.iter_mut() {
                strip_spans(child);
            }
        }
        Value::Array(items) => {
            for item in items {
                strip_spans(item);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Literal, Span};

    fn span() -> Span {
        Span::dummy()
    }

    /// [SR-024] 自检:自底向上拼装出来的根节点规范化文本,必须与整棵树
    /// 一次性序列化出来的文本**逐字节相同**(子节点片段复用 ⇒ 拼回去要
    /// 还原成原样)。
    fn assert_canon_roundtrip(e: &Expr) {
        let mut value = serde_json::to_value(e).expect("Expr is always serializable");
        strip_spans(&mut value);
        let whole = canonical_text(&value);
        let prefix = pick_marker_prefix(&whole);
        let (_node, canon) = build_node(e, &mut value, None, "t.wll:fn:<top>/body", &prefix);
        let rebuilt = canon_to_string(&canon);
        if rebuilt != whole {
            let at = rebuilt
                .bytes()
                .zip(whole.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(rebuilt.len().min(whole.len()));
            let lo = at.saturating_sub(40);
            panic!(
                "canonical text mismatch at byte {at}\n  rebuilt: ...{}\n  whole:   ...{}\n  rebuilt len={} whole len={}",
                &rebuilt[lo..(at + 40).min(rebuilt.len())],
                &whole[lo..(at + 40).min(whole.len())],
                rebuilt.len(),
                whole.len()
            );
        }
    }

    #[test]
    fn canon_roundtrip_leaf() {
        assert_canon_roundtrip(&Expr::Literal(Literal::Integer(1), span()));
    }

    #[test]
    fn canon_roundtrip_nested() {
        let mut e = Expr::Literal(Literal::Integer(1), span());
        for i in 0..5 {
            e = Expr::Ok {
                value: Box::new(e),
                span: span(),
            };
            let _ = i;
        }
        assert_canon_roundtrip(&e);
    }

    #[test]
    fn canon_roundtrip_dict_and_match() {
        assert_canon_roundtrip(&Expr::Dict {
            entries: vec![
                (
                    Expr::Literal(Literal::String("k".into()), span()),
                    Expr::Literal(Literal::Integer(2), span()),
                ),
                (
                    Expr::Literal(Literal::String("j".into()), span()),
                    Expr::Literal(Literal::Integer(3), span()),
                ),
            ],
            span: span(),
        });
    }

    #[test]
    fn canon_roundtrip_block_let_call() {
        assert_canon_roundtrip(&Expr::Block {
            exprs: vec![
                Expr::Let {
                    name: "x".into(),
                    mut_: false,
                    type_annotation: None,
                    value: Box::new(Expr::Literal(Literal::Integer(1), span())),
                    span: span(),
                },
                Expr::Call {
                    name: "PRINT".into(),
                    args: vec![Expr::Var("x".into(), span())],
                    span: span(),
                },
            ],
            span: span(),
        });
    }

    /// 旧算法(逐节点整子树序列化)的规范��文本,用来做逐字节对照。
    fn legacy_canonical(e: &Expr) -> String {
        let mut v = serde_json::to_value(e).expect("Expr is always serializable");
        strip_spans(&mut v);
        serde_json::to_string(&v).expect("Value re-serialization")
    }

    /// 「扫帚」形状:`depth` 层 `OK` 链,最内层挂 `width` 个字面量叶子。
    fn broom(depth: usize, width: usize) -> Expr {
        let s = span();
        let mut e = Expr::Array {
            items: (0..width)
                .map(|_| Expr::Literal(Literal::Integer(1), s.clone()))
                .collect(),
            span: s.clone(),
        };
        for _ in 0..depth {
            e = Expr::Ok {
                value: Box::new(e),
                span: s.clone(),
            };
        }
        e
    }

    /// 旧算法(逐节点整子树序列化)算出来的稳定树 —— 逐节点对照用。
    fn legacy_build(e: &Expr, parent_id: Option<String>, path: &str) -> StableNode {
        let mut children = Vec::new();
        for (sibling, fe) in child_edges(e).into_iter().enumerate() {
            let child_path = match &fe.fn_segment {
                Some(name) => format!("{}/fn:{}/body:{}", path, name, sibling),
                None => format!("{}/{}:{}", path, fe.label, sibling),
            };
            children.push(legacy_build(fe.expr, Some(path.to_string()), &child_path));
        }
        let mut v = serde_json::to_value(e).expect("Expr is always serializable");
        strip_spans(&mut v);
        let canonical = serde_json::to_string(&v).expect("Value re-serialization");
        StableNode {
            node_id: path.to_string(),
            parent_id,
            kind: kind_of(e).to_string(),
            span: e.span().clone(),
            hash: format!("sha256:{}", crate::sha256::sha256_hex(canonical.as_bytes())),
            children,
        }
    }

    /// [SR-024] 宽树上的**逐节点逐字节对照**:新实现(自底向上复用)算出的
    /// 每个节点摘要,必须与旧算法(逐节点整子树序列化)逐字节相同。
    #[test]
    fn wide_tree_hashes_match_the_legacy_algorithm() {
        for (depth, width) in [(1usize, 1usize), (3, 5), (8, 40), (40, 500)] {
            let e = broom(depth, width);

            let legacy = legacy_build(&e, None, "t.wll:fn:<top>/body");

            let mut value = serde_json::to_value(&e).expect("Expr is always serializable");
            strip_spans(&mut value);
            let prefix = pick_marker_prefix(&canonical_text(&value));
            let (new_node, canon) =
                build_node(&e, &mut value, None, "t.wll:fn:<top>/body", &prefix);

            assert_eq!(
                canon_to_string(&canon),
                legacy_canonical(&e),
                "depth={depth} width={width}: root canonical text"
            );
            assert_eq!(
                new_node, legacy,
                "depth={depth} width={width}: stable tree must be byte-identical"
            );
        }
    }

    /// [SR-024] 计数器口径对照:新实现喂进 SHA-256 的字节数,必须**恰好**
    /// 等于旧算法口径下的 Σ|规范���文本|(每个节点的摘要覆盖整棵子树 ⇒
    /// 摘要输入字节 = 各节点规范文本长度之和)。这同时证明:
    /// ① 计数器没有漏计/多计;② 新实现没有少喂字节(摘要输入不变)。
    #[test]
    fn hash_input_bytes_match_the_legacy_sum() {
        fn legacy_sum(e: &Expr) -> u64 {
            let mut v = serde_json::to_value(e).expect("Expr is always serializable");
            strip_spans(&mut v);
            let canonical = serde_json::to_string(&v).expect("Value re-serialization");
            let mut total = canonical.len() as u64;
            for fe in child_edges(e) {
                total += legacy_sum(fe.expr);
            }
            total
        }
        for (depth, width) in [(4usize, 10usize), (8, 40), (32, 967)] {
            let e = broom(depth, width);
            let legacy_total = legacy_sum(&e);
            reset_stable_work_counters();
            let _tree = stable_tree(&e, "t.wll");
            let c = stable_work_counters();
            assert_eq!(
                c.hashed_bytes, legacy_total,
                "depth={depth} width={width}: hash input bytes must match the legacy sum"
            );
            assert!(c.value_nodes_scanned > 0);
            assert!(c.canonical_bytes_serialized > 0);
            assert!(c.nodes_built > 0);
        }
    }
}
