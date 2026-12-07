//! SR-024 工作量守卫 —— `stable_tree` 的**序列化 / 重扫**工作量必须**线性**
//! 于节点数(修复前是 O(n·depth))。
//!
//! 计量口径:**确定性工作量计数**(线程局部),**不看墙钟比值**。
//! 计量点都在被测结构内部:
//! - `strip_spans` —— 值树重扫(修复前每个节点各扫一遍自己的整棵子树);
//! - `canonical_text` —— 规范化 JSON 文本的物化;
//! - `hash_canon` —— 喂进 SHA-256 的字节数。
//!
//! ⚠ 节点的 `hash` 覆盖**整棵子树**(改任何后代都改摘要)是既有语义 ⇒
//! `hashed_bytes` 仍是 O(n·depth),那是**语义决定的固有下界**,不是本次
//! 缺陷;本守卫盯的是被消掉的那一份(重扫 + 重复物化)。
//!
//! 跑法(打印三档读数):
//! ```text
//! cargo test --locked --release -p wlwl-ast --test stable_work_guard -- --nocapture
//! ```

use wlwl_ast::stable::{reset_stable_work_counters, stable_tree, stable_work_counters};
use wlwl_ast::{Expr, Literal, Span};

/// 「扫帚」形状:`depth` 层 `OK` 链,最内层挂 `width` 个字面量叶子。
///
/// 为什么是这个形状:修复前「逐节点整子树序列化」的总代价
/// = Σ_v 子树大小(v) = **Σ_v 深度(v)** —— 跟所有节点的 doc-id 路径长度之和
/// 是同一个量。深度 d 线性放大 ⇒ 修复前的工作量是 O(n·d);d = Θ(n) 时
/// 就是审计说的 O(n²)。
fn broom(depth: usize, width: usize) -> Expr {
    let span = Span::dummy();
    let mut e = Expr::Array {
        items: (0..width)
            .map(|_| Expr::Literal(Literal::Integer(1), span.clone()))
            .collect(),
        span: span.clone(),
    };
    for _ in 0..depth {
        e = Expr::Ok {
            value: Box::new(e),
            span: span.clone(),
        };
    }
    e
}

fn count_nodes(n: &wlwl_ast::stable::StableNode) -> usize {
    1 + n.children.iter().map(count_nodes).sum::<usize>()
}

/// 造一棵 `nodes` 个节点的树,量一次工作量。深度取 ⌈√nodes⌉(随规模增长,
/// 好让「修复前的 O(n·d)」在两档之间就能看出趋势)。
///
/// ⚠ 测量跑在**大栈线程**里:`stable_tree` 是递归实现,栈深 ∝ 树深
/// (旧实现与新实现在这一点上**完全一样**:release 下都是深度 1000 可过、
/// 2000 栈溢出 —— 这是**既有**限制,不在 SR-024 范围内)。测试线程默认
/// 2MB 栈,扛不住 debug 构建的大帧,故显式放大。
fn measure(nodes: usize) -> (usize, wlwl_ast::stable::StableWorkCounters) {
    let depth = (nodes as f64).sqrt().ceil() as usize;
    let width = nodes - depth - 1;
    let ast = broom(depth, width);

    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(move || {
            reset_stable_work_counters();
            let tree = stable_tree(&ast, "t.wll");
            let counters = stable_work_counters();
            (count_nodes(&tree), counters)
        })
        .expect("spawn measurement thread")
        .join()
        .expect("measurement thread must not panic")
}

/// 规模档位。
///
/// ⚠ **debug 构建只跑 1k / 10k**:50k 档的摘要输入是 371MB,而 debug 构建的
/// 纯 Rust SHA-256 只有 ~15MB/s ⇒ 单这一档就要 25s。50k 档在 release 构建
/// 里跑(命令见文件头),那里是秒级。
const TIERS: &[usize] = if cfg!(debug_assertions) {
    &[1_000, 10_000]
} else {
    &[1_000, 10_000, 50_000]
};

#[test]
fn stable_tree_work_is_linear_in_node_count() {
    for nodes in TIERS.iter().copied() {
        let (built, c) = measure(nodes);
        println!(
            "SR-024 tier N={} nodes_built={} value_nodes_scanned={} canonical_bytes_serialized={} hashed_bytes={}",
            nodes,
            built,
            c.value_nodes_scanned,
            c.canonical_bytes_serialized,
            c.hashed_bytes
        );

        // 产出规模对得上(下界:确实干活了)。
        assert_eq!(built, nodes, "stable node count mismatch");
        assert!(c.nodes_built > 0, "node counter must be positive");
        assert!(c.value_nodes_scanned > 0, "scan counter must be positive");
        assert!(
            c.canonical_bytes_serialized > 0,
            "serialization counter must be positive"
        );
        assert!(c.hashed_bytes > 0, "hash counter must be positive");

        // 上界:重扫与重复物化都必须是**线性**的。
        assert!(
            c.value_nodes_scanned <= 8 * nodes as u64,
            "value rescan must stay linear in node count: {} for {nodes} nodes",
            c.value_nodes_scanned
        );
        assert!(
            c.canonical_bytes_serialized <= 128 * nodes as u64,
            "canonical text materialization must stay linear in node count: {} for {nodes} nodes",
            c.canonical_bytes_serialized
        );

        // 摘要覆盖整棵子树 ⇒ 摘要输入字节 ≥ 规范化文本字节(固有下界)。
        assert!(
            c.hashed_bytes >= c.canonical_bytes_serialized,
            "hash input must cover the whole subtree"
        );
    }
}
