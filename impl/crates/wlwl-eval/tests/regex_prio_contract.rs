//! SR-053 定案契约 —— regex 的**优先级路径封顶**(`PRIO_MAX`)与规范 §16.2
//! **leftmost-first** 的交互。
//!
//! ── 缺陷(审计报告 `docs/plan/wlwl-v0.12.1-static-review-20261128.md`
//! §6「A7 文本/安全面」SR-053 条 + §11「测试盲区」第 5 条)
//!
//! regex 的 Pike VM 用一条「分支选择路径」(`prio`)当**跨输入位置**的裁决键:
//! 每过一次 `Split`,高优先级支追加 `0`、低优先级支追加 `1`,候选之间按
//! `(起点, prio, 抵达顺序)` 字典序比大小。`prio` 的长度被封顶在
//! `PRIO_MAX` —— **旧值 64**。
//!
//! ⚠ **旧封顶是个未经校准的猜测**:旧注释写着「交替的选择深度是模式里的
//! **分支数**,与输入长度无关,64 绰绰有余」—— 但**嵌套**交替的深度是**括号
//! 嵌套层数**(编译期那道闸 `MAX_NEST` = 256),**平铺**交替的深度是**支数**。
//! ⇒ 判别位一旦落到第 65 格之后,同一左端的多个候选 `prio` **塌成同一向量**
//! ⇒ 裁决权**全部**落到第三键(抵达顺序)⇒ 规范 §16.2 的 leftmost-first
//! **被违反**(实测取到**左最长**的那条分支)。
//!
//! ── 实测读数(本文件的用例跑出来的)
//!
//! 判别式取 `(?:P|PQ)` 打在输入 `"PQ"` 上:两条支**都**能匹配(左端相同),
//! leftmost-first 要求取**第一条**(`P`);左最长会取 `PQ`。
//!
//! | 模式形状 | 旧构建(`PRIO_MAX = 64`) | 新构建(`PRIO_MAX = 256`) |
//! |---|---|---|
//! | 嵌套交替 深 0–63 | `P` ✅ | `P` ✅ |
//! | 嵌套交替 深 64–255 | **`PQ` ❌**(取成左最长) | `P` ✅ |
//! | 平铺交替 257 支以内 | `P` ✅ | `P` ✅ |
//! | 平铺交替 258 支起 | **`PQ` ❌** | **`PQ` ❌**(已知残余,见下) |
//!
//! 复现:`cargo test --locked -p wlwl-eval --test regex_prio_contract`
//!
//! ── 期望值的出处
//!
//! **不是**本实现的输出,而是 **Python `re`**(独立的第二实现,leftmost-first
//! 与 §16.2 同族)。逐条对过:
//!
//! ```text
//! >>> import re
//! >>> re.search('(?:z|'*64 + '(?:P|PQ)' + ')'*64, 'PQ').group()
//! 'P'
//! ```
//!
//! ── 修法:`PRIO_MAX` 与 `MAX_NEST` 联动(64 → 256)
//!
//! `prio` 的长度由**模式里的分支深度**决定(与输入长度无关 —— 贪婪延伸那部分
//! 由「后到者更完整」这条抵达顺序规则兜底)。而模式的最大结构深度由编译期
//! 那道闸 `MAX_NEST` = 256 钉死 ⇒ **封顶必须 ≥ 它**:
//! 嵌套交替链深 d ⇒ 它占 d + 1 层括号 ⇒ d ≤ 255 ⇒ 通往最深判别位的路径
//! ≤ 256 格 ⇒ **判别位永远落在封顶内**。
//!
//! ⚠ **残余(已知,本条不修)**:路径长度也能被**平铺**交替顶上去(平铺 N 支的
//! 第 i 支要连过 i 个 `Split`)⇒ 平铺交替**超过 256 支**时判别位仍会被挤出
//! 封顶(见上表最后一行)。彻底修它要**无界路径**(或把交替编译成平衡树、把
//! 路径长度压成 log₂ 支数)—— 那是 VM 的结构性改造,须单独立项。

mod common;

use std::path::PathBuf;
use wlwl_eval::Evaluator;

fn scratch_dir() -> PathBuf {
    common::scratch("wlwl_regex_prio")
}

/// 跑一段 WLWL 源,回它的显示值(诊断回 `!E0030 …` 那种形状)。
///
/// ⚠ 每次 `Evaluator::new()` 都要重建 stdlib ⇒ **慢**(实测每次约 2 s)⇒
/// 本文件把一批读数**塞进同一条程序**里跑(`sweep`),而不是一条一个用例。
fn actual(src: &str) -> String {
    let ast =
        wlwl_parser::parse(src, "t.wll").unwrap_or_else(|e| panic!("case must parse: {src}\n{e}"));
    let mut ev = Evaluator::new().with_base_dir(scratch_dir());
    match ev.eval(&ast) {
        Ok(v) => v.display(),
        Err(e) => {
            let code = e.diagnostic().code.as_str();
            if e.diagnostic().message.is_empty() {
                format!("!{code}")
            } else {
                format!("!{code} {}", e.diagnostic().message)
            }
        }
    }
}

/// 造一条「嵌套交替链深 `forced`」的模式。
///
/// 形状:`(?:z|(?:z|…(?:P|PQ)…))` —— 外层每层都是 `z` 与「下一层」的交替;
/// `z` 在输入 `"PQ"` 上**永不匹配** ⇒ 每层只有低优先级支活下来 ⇒ 通往最内层
/// 判别式的路上**恰好 `forced` 个 `Split`** ⇒ `prio` 的长度 = `forced` + 1。
///
/// 最内层 `(?:P|PQ)` 是**判别式**:两条支都匹配(左端相同),leftmost-first
/// 要求取第一条(`P`)。
///
/// ⚠ 用**非捕获组** `(?:…)`:捕获组会给结果塞 65 个空组,读数噪声大且与
/// 判别式无关。
fn nested_pattern(forced: usize) -> String {
    let mut p = String::new();
    for _ in 0..forced {
        p.push_str("(?:z|");
    }
    p.push_str("(?:P|PQ)");
    for _ in 0..forced {
        p.push(')');
    }
    p
}

/// 造一条「平铺交替、失败支 `fail` 条」的模式:`zz|zz|…|P|PQ`。
///
/// 前 `fail` 支在 `"PQ"` 上永不匹配 ⇒ 只有最后两支能匹配 ⇒ 判别位是
/// 「通往 `P` 那支」的最后一位(下标 `fail`)。
fn flat_pattern(fail: usize) -> String {
    let mut p = String::new();
    for _ in 0..fail {
        p.push_str("zz|");
    }
    p.push_str("P|PQ");
    p
}

/// 一条程序里跑一批读数(每次 `Evaluator::new()` 要重建 stdlib ⇒ 慢)。
fn sweep(exprs: &[String]) -> Vec<String> {
    let mut src = String::from(r#"IMPORT("wlwl:std.regex", ["RE", "RE_SEARCH"]); ["#);
    src.push_str(&exprs.join(", "));
    src.push(']');
    let got = actual(&src);
    assert!(
        got.starts_with('[') && got.ends_with(']'),
        "sweep did not produce an array: {got}"
    );
    got[1..got.len() - 1]
        .split(", ")
        .map(|s| s.to_string())
        .collect()
}

/// 判别式的期望读数:leftmost-first ⇒ 第一条支 `P`。
const WANT: &str = "P";

/// ⚠ **这条是 SR-053 的定案守卫**:嵌套交替深过 `PRIO_MAX` 之后,leftmost-first
/// 的裁决键(`prio`)塌缩 ⇒ 旧构建取到**左最长**的 `PQ`。
///
/// 期望值来自 Python `re`(独立第二实现,见文件头);**不是**抄本实现输出。
#[test]
fn nested_alternation_past_the_priority_cap_still_takes_the_leftmost_first_branch() {
    // ⚠ **深度两侧都要断**:63 与 64 是旧封顶(64)的两侧,255 是编译期
    // `MAX_NEST`(256)允许的**最深**嵌套交替(`nested_pattern(255)` = 256 层
    // 括号)—— 也就是说 255 是「封顶刚好够用」的那一档。
    let depths = [
        0usize, 1, 30, 60, 61, 62, 63, 64, 65, 66, 100, 200, 253, 254, 255,
    ];
    let got = sweep(
        &depths
            .iter()
            .map(|d| format!(r#"RE_SEARCH(RE("{}"), "PQ").matched"#, nested_pattern(*d)))
            .collect::<Vec<_>>(),
    );
    assert_eq!(got.len(), depths.len(), "sweep lost a reading");
    for (d, g) in depths.iter().zip(got.iter()) {
        assert_eq!(
            g, WANT,
            "nested alternation of depth {d} must take the leftmost-first branch {WANT}, got {g}"
        );
    }
}

/// ⚠ **平铺交替是同一条缺陷的另一副面孔**:平铺 N 支的第 i 支要连过 i 个
/// `Split` ⇒ 路径长度 = 支序 ⇒ 判别位同样会被封顶挤出去(实测旧构建在 64 支
/// 起就取成 `PQ`)。
///
/// ⚠ 本条只钉**封顶内**的支数(≤ 256 支):再往上(≥ 257 支)判别位仍会掉出
/// 封顶 —— 那是**已知残余**,要无界路径才能修,须单独立项(见文件头)⇒
/// **不在这里钉死错误行为**(钉死等于把 bug 写成契约)。
#[test]
fn flat_alternation_past_the_priority_cap_still_takes_the_leftmost_first_branch() {
    let fails = [0usize, 30, 60, 61, 62, 63, 64, 65, 66, 100, 200, 254, 255];
    let got = sweep(
        &fails
            .iter()
            .map(|f| format!(r#"RE_SEARCH(RE("{}"), "PQ").matched"#, flat_pattern(*f)))
            .collect::<Vec<_>>(),
    );
    assert_eq!(got.len(), fails.len(), "sweep lost a reading");
    for (f, g) in fails.iter().zip(got.iter()) {
        assert_eq!(
            g, WANT,
            "flat alternation with {f} failing branches must take the leftmost-first \
             branch {WANT}, got {g}"
        );
    }
}

/// ⚠ **封顶与编译期闸必须同一条线**:最深合法的嵌套交替(255 层强制 + 1 层
/// 判别式 = 256 层括号)正好落在 `PRIO_MAX` = `MAX_NEST` = 256 的覆盖范围里;
/// 再深一层就是编译期 `E0030`(§16.5 的「括号嵌套深度上限 256」)。
///
/// 这条把「256 这个数」的**来源**钉住:它不是随手取的,它是编译期那道闸。
#[test]
fn the_deepest_legal_nested_alternation_is_exactly_the_cap_and_one_more_is_e0030() {
    // 256 层括号 ⇒ 合法(与 `MAX_NEST` 同侧)⇒ 判别式照常走 leftmost-first。
    let at_limit = actual(&format!(
        r#"IMPORT("wlwl:std.regex", ["RE", "RE_SEARCH"]); RE_SEARCH(RE("{}"), "PQ").matched"#,
        nested_pattern(255)
    ));
    assert_eq!(
        at_limit, WANT,
        "the deepest legal nested alternation must still take {WANT}, got {at_limit}"
    );

    // 257 层括号 ⇒ 编译期优雅中止(不是崩)。
    let past = actual(&format!(
        r#"IMPORT("wlwl:std.regex", ["RE", "RE_SEARCH"]); RE_SEARCH(RE("{}"), "PQ").matched"#,
        nested_pattern(256)
    ));
    assert!(
        past.starts_with("!E0030") && past.contains("pattern nests too deeply"),
        "one level past the nesting gate must be a graceful E0030, got: {past}"
    );
}
