//! [SR-057] `wlwl lsp` 的**退出码** —— LSP 生命周期契约。
//!
//! # 缺陷
//!
//! `lsp.rs` 此前把 `exit` 与 `shutdown` 记在**同一个**标志上
//! (`shutdown_requested`)⇒ 「**没收到过** `shutdown`」这件事**根本没法
//! 表达** ⇒ 未 `shutdown` 就 `exit` 也走「成功退出」那条路(退出码 `0`)。
//!
//! # 依据
//!
//! **LSP 3.17 · Exit Notification**:
//!
//! > A notification to ask the server to exit its process.
//! > The server should exit with `success` code 0 if the shutdown request has
//! > been received before; otherwise with `error` code 1.
//!
//! (https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#exit)
//!
//! **语言核心册 §11.4 的退出码表**:
//!
//! | 退出码 | 含义 |
//! |---|---|
//! | `0` | 成功 |
//! | `1` | 程序不对:运行期诊断,或静态层拦下的类型 / 契约诊断 |
//! | `2` | 命令行用法错误(未知子命令、缺参数、互斥选项) |
//! | `3` | 有输入文件没能解析出来 |
//!
//! ⇒ 客户端**没按 LSP 的生命周期走**(没 `shutdown` 就 `exit`)= **客户端的
//! 程序不对** ⇒ 归 **`1`**。
//!
//! ⚠ **不是 `3`**:那一条讲的是「有输入文件没能解析出来」(SR-056 的畸形帧
//!   用的就是它)—— 本条**没有**任何输入解析失败,是**协议生命周期**用错了。
//! ⚠ **不是 `2`**:那一条讲的是 **wlwl 自己的命令行**用法错误。
//! ⚠ **不是 `101`**:那一条是「实现内部崩溃」—— 这里没有任何崩溃。
//!
//! # 手法
//!
//! 与 `lsp_smoke.rs` / `lsp_frame_limit_contract.rs` 同款:起**真的子进程**,
//! 把 JSON-RPC 帧写进它的 stdin、从 stdout 读回来(`CARGO_BIN_EXE_wlwl` 由
//! cargo 为 bin 目标提供)。
//!
//! 跑法:
//!
//! ```text
//! cargo test --locked -p wlwl-cli --test sr057_lsp_exit_contract
//! ```

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// LSP 规范:先收到过 `shutdown` ⇒ 成功码。
const EXIT_SUCCESS: i32 = 0;
/// LSP 规范:没收到过 `shutdown` ⇒ 错误码。
const EXIT_LSP_ERROR: i32 = 1;

fn wlwl_exe() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_wlwl") {
        let p = PathBuf::from(p);
        if p.exists() {
            return p;
        }
    }
    panic!("CARGO_BIN_EXE_wlwl is not set; run this through `cargo test`");
}

/// 读一帧;收尾行返回 `None`。
fn read_frame(r: &mut impl BufRead) -> Option<String> {
    let mut len: Option<usize> = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let t = line.trim_end_matches(['\r', '\n']);
        if t.is_empty() {
            break;
        }
        if let Some((k, v)) = t.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().ok();
            }
        }
    }
    let mut buf = vec![0u8; len?];
    r.read_exact(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

/// 一条 JSON-RPC 消息 → 一帧。
fn frame(payload: &str) -> String {
    format!("Content-Length: {}\r\n\r\n{payload}", payload.len())
}

/// 起一个 `wlwl lsp` 子进程,把 `payloads` 逐条写进 stdin,然后收工。
///
/// 返回 `(服务端吐回来的帧, 退出码)`。
fn run_lsp(payloads: &[&str]) -> (Vec<String>, i32) {
    let mut child = Command::new(wlwl_exe())
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("wlwl lsp must start");
    {
        let mut stdin = child.stdin.take().expect("stdin");
        for payload in payloads {
            // 写不动就说明对端已经收工了 —— 那也算「没有卡住」。
            let _ = stdin.write_all(frame(payload).as_bytes());
            let _ = stdin.flush();
        }
        drop(stdin);
    }
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout"));
    let mut frames = Vec::new();
    while let Some(f) = read_frame(&mut stdout) {
        frames.push(f);
    }
    let status = child.wait().expect("the server must exit");
    let code = status.code().unwrap_or(-1);
    (frames, code)
}

/// `initialize` 请求。
const INITIALIZE: &str =
    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}"#;
/// `shutdown` 请求。
const SHUTDOWN: &str = r#"{"jsonrpc":"2.0","id":2,"method":"shutdown","params":null}"#;
/// `exit` 通知。
const EXIT: &str = r#"{"jsonrpc":"2.0","method":"exit"}"#;

// ── T1:未 `shutdown` 就 `exit` ⇒ 非零 ───────────────────────────────────

/// ✅ **主守卫**:`exit` **没有** preceded by `shutdown` ⇒ 退出码 **1**。
///
/// ⚠ **负向验证**:把 `lsp.rs` 的 `exit` 分支改回
///   `self.shutdown_requested = true`(即旧形态)⇒ 退出码回到 `0` ⇒ 本用例
///   **必红**。
#[test]
fn t1_exit_without_shutdown_exits_with_the_lsp_error_code() {
    let (_frames, code) = run_lsp(&[EXIT]);
    assert_eq!(
        code, EXIT_LSP_ERROR,
        "an `exit` without a preceding `shutdown` must exit with the LSP error code \
         (SR-057), got {code}"
    );
}

/// ✅ **主守卫(带握手)**:`initialize` → `exit`(仍**没有** `shutdown`)
/// ⇒ 退出码 **1**,而且 `initialize` **照常被服务**。
///
/// ⚠ 这条同时钉住「退出码改了,但服务能力没坏」。
#[test]
fn t2_initialize_then_exit_without_shutdown_exits_with_the_lsp_error_code() {
    let (frames, code) = run_lsp(&[INITIALIZE, EXIT]);
    assert!(
        frames.iter().any(|f| f.contains("capabilities")),
        "the server must still answer `initialize`, got: {frames:?}"
    );
    assert_eq!(
        code, EXIT_LSP_ERROR,
        "an `exit` without a preceding `shutdown` must exit with the LSP error code \
         (SR-057), got {code}"
    );
}

// ── T2:先 `shutdown` ⇒ 成功 ────────────────────────────────────────────

/// ✅ **对照**:`shutdown` → `exit` ⇒ 退出码 **0**(LSP 规范的另一半)。
///
/// ⚠ 这条是**反向守卫**:把退出码**一律**改成 `1` ⇒ 本用例**必红**。
#[test]
fn t3_shutdown_then_exit_exits_successfully() {
    let (_frames, code) = run_lsp(&[SHUTDOWN, EXIT]);
    assert_eq!(
        code, EXIT_SUCCESS,
        "an `exit` after a `shutdown` must exit with the LSP success code (SR-057), got {code}"
    );
}

/// ✅ **反向守卫**:只是 `initialize`、然后 stdin 关闭 ⇒ 退出码仍是 **0**。
///
/// ⚠ 退出码的差别**只在 `exit` 那条路上** —— 别的收工路径(EOF)不许被
///   顺带改掉。
#[test]
fn t4_eof_without_exit_is_still_a_clean_exit() {
    let (frames, code) = run_lsp(&[INITIALIZE]);
    assert!(
        frames.iter().any(|f| f.contains("capabilities")),
        "the server must still answer `initialize`, got: {frames:?}"
    );
    assert_eq!(
        code, EXIT_SUCCESS,
        "an EOF (no `exit` at all) must stay a clean exit (SR-057), got {code}"
    );
}
