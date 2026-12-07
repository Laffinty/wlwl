//! [SR-056 · 2026-12-07] `wlwl lsp` 的**帧上限**契约 —— 畸形帧**不得**把进程
//! abort 掉。
//!
//! ## 缺陷
//!
//! `lsp.rs` 的 `read_frame` 此前按 `Content-Length` **无上限**分配
//! (`vec![0u8; len]`)⇒ 一个畸形头声明一个巨量长度就能让 allocator **abort**
//! 整个进程(不是 panic、不是诊断)⇒ 语言核心册 §11「失败可见」被破坏:
//! 进程死掉,诊断也跟着没了。帧头行同样**无上限**(`read_line`)。
//!
//! ## 契约断言什么
//!
//! 1. **不 abort**:畸形帧之后进程以**约定的退出码**收场(不是 101、不是被
//!    信号杀死、不是「卡住」)。
//! 2. **失败可见**:原因经 LSP 的 `window/logMessage` 通道报出去(传输层通道,
//!    **不新增 E/W 诊断码**)。
//! 3. **不误伤**:合法帧仍然正常服务(上限不能把正常客户端挡在门外)。
//!
//! 做法与 `lsp_smoke.rs` 同款:起**真的子进程**,把帧写进它的 stdin、从 stdout
//! 读回来(`CARGO_BIN_EXE_wlwl` 由 cargo 为 bin 目标提供)。
//!
//! 复现:`cargo test --locked -p wlwl-cli --test lsp_frame_limit_contract`

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// 约定的退出码:语言核心册 §11.4「读不出来的文本」= 3。
const EXIT_UNREADABLE: i32 = 3;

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

/// 起一个 `wlwl lsp` 子进程,把 `raw` 原样写进 stdin,然后收工。
fn run_lsp_with(raw: &[u8]) -> (Option<String>, i32) {
    let mut child = Command::new(wlwl_exe())
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("wlwl lsp must start");
    {
        let mut stdin = child.stdin.take().expect("stdin");
        // 写不动就说明对端已经收工了 —— 那也算「没有 abort」。
        let _ = stdin.write_all(raw);
        let _ = stdin.flush();
        drop(stdin);
    }
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout"));
    // ⚠ **要解帧**,不能只 `read_line` 一行 —— stdout 的第一行是
    //   `Content-Length: N`,载荷在空行之后。
    let first = read_frame(&mut stdout);
    let status = child.wait().expect("the server must exit");
    let code = status.code().unwrap_or(-1);
    (first, code)
}

/// **超大 `Content-Length`** ⇒ 不 abort、退出码 = 3、有诊断。
#[test]
fn an_oversized_content_length_does_not_abort_the_process() {
    // 声明 1 TiB —— 修复前这一行就是 `vec![0u8; 1099511627776]` ⇒ abort。
    let raw = b"Content-Length: 1099511627776\r\n\r\n";
    let (first, code) = run_lsp_with(raw);
    assert_eq!(
        code, EXIT_UNREADABLE,
        "expected exit {EXIT_UNREADABLE} (读不出来的文本), got {code}"
    );
    let first = first.expect("the server must report the violation");
    assert!(
        first.contains("window/logMessage"),
        "expected a window/logMessage notification, got: {first}"
    );
    assert!(
        first.contains("超过帧上限"),
        "the report must name the cause, got: {first}"
    );
}

/// **超长帧头行** ⇒ 同样不 abort、退出码 = 3。
#[test]
fn an_oversized_header_line_does_not_abort_the_process() {
    let mut raw = String::from("X-Filler: ");
    raw.push_str(&"a".repeat(64 * 1024));
    raw.push_str("\r\n\r\n");
    let (first, code) = run_lsp_with(raw.as_bytes());
    assert_eq!(
        code, EXIT_UNREADABLE,
        "expected exit {EXIT_UNREADABLE}, got {code}"
    );
    let first = first.expect("the server must report the violation");
    assert!(first.contains("window/logMessage"), "got: {first}");
    assert!(
        first.contains("帧头行"),
        "the report must name the cause, got: {first}"
    );
}

/// **合法帧不误伤**:上限不能把正常客户端挡在门外。
#[test]
fn a_normal_frame_is_still_served_after_the_limit_exists() {
    let payload = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}"#;
    let raw = format!("Content-Length: {}\r\n\r\n{payload}", payload.len());
    let (first, code) = run_lsp_with(raw.as_bytes());
    assert_eq!(
        code, 0,
        "a normal session must still exit cleanly, got {code}"
    );
    let first = first.expect("the server must answer initialize");
    assert!(first.contains("hoverProvider"), "got: {first}");
}
