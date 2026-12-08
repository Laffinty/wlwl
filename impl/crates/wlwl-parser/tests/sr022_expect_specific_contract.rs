//! [SR-022] `expect_specific` 的热路径工作量契约。
//!
//! ## 缺陷
//!
//! `expect_specific` **无条件** `self.peek().clone()` + `format!("{:?}", peeked)`
//! ⇒ 解析主通道每个标点白付一次 Debug 格式化分配（**哪怕匹配成功**）。
//!
//! ## 判据（确定性工作量计数，**不看墙钟比值**，D13-092）
//!
//! - 成功路径：`expect_calls > 0`（**证明计数器是活的**）且
//!   `debug_formats == 0`；
//! - 失败路径：`debug_formats == 1`（一次失配 ⇒ 一次物化），且诊断报文
//!   **仍然**指名实际 token（重构没有改报文）。
//!
//! ## 负向验证
//!
//! 把 `expect_specific` 改回缺陷形态（无条件物化 + 无条件克隆）⇒ 成功路径的
//! `debug_formats` 变成 `expect_calls`（> 0）⇒ 第一条断言**必红**。

use wlwl_parser::{parse, parser_work_counters, reset_parser_work_counters};

/// 一段合法程序：标点密集 ⇒ `expect_specific` 被调用很多次。
const VALID_SRC: &str = "\
LET(a, 1);
LET(b, [1, 2, 3]);
LET(c, [\"k\": 1, \"j\": 2]);
IF(>(a, 0), LET(d, 1), LET(d, 2));
";

#[test]
fn the_success_path_materializes_no_debug_text() {
    reset_parser_work_counters();
    parse(VALID_SRC, "t.wll").expect("the fixture must parse");
    let c = parser_work_counters();
    assert!(
        c.expect_calls > 0,
        "the counter must be live (otherwise `debug_formats == 0` proves nothing): {c:?}"
    );
    assert_eq!(
        c.debug_formats, 0,
        "the success path must not materialize any debug text: {c:?}"
    );
}

#[test]
fn one_mismatch_materializes_exactly_one_debug_text() {
    reset_parser_work_counters();
    let err = parse("LET(x 1);", "t.wll").expect_err("the fixture must not parse");
    let c = parser_work_counters();
    assert_eq!(
        c.debug_formats, 1,
        "one mismatch must materialize exactly one debug text: {c:?}"
    );
    // 报文仍然指名实际 token（重构没有改它）。
    let d = err.diagnostic();
    assert!(
        d.message.contains("expected ','"),
        "the diagnostic must still name the expected token: {}",
        d.message
    );
    assert!(
        d.message.contains("got Integer"),
        "the diagnostic must still name the actual token: {}",
        d.message
    );
}

#[test]
fn the_counter_is_per_thread_and_resettable() {
    reset_parser_work_counters();
    assert_eq!(parser_work_counters(), Default::default());
    parse(VALID_SRC, "t.wll").expect("the fixture must parse");
    let first = parser_work_counters();
    assert!(first.expect_calls > 0, "{first:?}");
    reset_parser_work_counters();
    assert_eq!(
        parser_work_counters().expect_calls,
        0,
        "the counter must be resettable between measurements"
    );
}
