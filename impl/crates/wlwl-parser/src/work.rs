//! 解析热路径的**确定性工作量计数**（[SR-022]）。
//!
//! ## 为什么要有它
//!
//! [SR-022] 的缺陷是「优化没有可观察的判据」：`expect_specific` 修复前
//! **无条件** `self.peek().clone()` + `format!("{:?}", peeked)` ⇒ 解析主通道
//! 每个标点都白付一次 Debug 格式化分配（**哪怕匹配成功**）。只读代码看不出
//! 这笔开销消掉了 ⇒ 需要一个**确定性**的计量点。
//!
//! ## 纪律
//!
//! - **确定性工作量计数，不是墙钟比值**（D13-092）⇒ 计数器的单位是
//!   「物化了几次调试文本」，与机器快慢无关。
//! - **线程局部，不是 `static`**（同 `wlwl_ast::stable_work_counters` 与
//!   `wlwl_value::value_work_counters` 的体例）——`cargo test` 的用例
//!   **并行**跑，全局计数会被别的用例搅浑 ⇒ 每个用例只看见自己那次运行的
//!   工作量。
//! - **计量点收在原语内部**：计数器在**格式化发生的地方**自增，不是
//!   「事后统计调用次数」。

use std::cell::Cell;

/// [SR-022] 解析器的**确定性工作量计数**（线程局部）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ParserWorkCounters {
    /// `expect_specific` 的**调用次数**。
    ///
    /// 它的作用是**证明计数器是活的**：成功路径上 `debug_formats` 恒为 0，
    /// 若没有这一项，「0 次格式化」可能只是「计数器根本没接上」。
    pub expect_calls: u64,
    /// `expect_specific` 里**被物化**的「实际 token」调试文本条数
    /// —— 计量点在格式化原语内部。
    ///
    /// 修复前：每次 `expect_specific`（**包括每次成功匹配**）都无条件
    /// `format!("{:?}", …)` ⇒ 成功路径上的这个数等于调用次数。
    /// 修复后：**只在不匹配（错误分支）**才物化 ⇒ 成功路径恒为 0，
    /// 而错误路径恰好 1 次。
    pub debug_formats: u64,
}

thread_local! {
    static PARSER_WORK: Cell<ParserWorkCounters> = Cell::new(ParserWorkCounters::default());
}

/// 读**当前线程**的解析工作量计数。**只给测试与基准读**（同
/// `wlwl_ast::stable_work_counters` 的体例：不做运行时警告 —— 警告通道
/// 无人排空，走它等于静默丢弃）。
pub fn parser_work_counters() -> ParserWorkCounters {
    PARSER_WORK.with(|c| c.get())
}

/// 清零**当前线程**的解析工作量计数。**只给测试与基准读**。
pub fn reset_parser_work_counters() {
    PARSER_WORK.with(|c| c.set(ParserWorkCounters::default()));
}

/// 累加当前线程的工作量计数。
pub(crate) fn add_parser_work(f: impl FnOnce(&mut ParserWorkCounters)) {
    PARSER_WORK.with(|c| {
        let mut w = c.get();
        f(&mut w);
        c.set(w);
    });
}
