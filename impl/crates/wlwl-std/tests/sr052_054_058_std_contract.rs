//! [SR-052 / SR-054 / SR-058] `wlwl-std` 的三条契约。
//!
//! | 条 | 钉的是 | 落点 |
//! |---|---|---|
//! | [SR-052] | `PRINT` / `PRINT_ERR` 写失败**不 panic**,而是产 `E0060` 诊断 | [`io::std_print`] / [`io::std_print_err`] |
//! | [SR-054] | `RE_*` 四个成员对主串**只物化一次**(`Vec<char>`) | [`regex::re_search`] 等 |
//! | [SR-058] | `PROCESS_RUN` 超时路径的 `taskkill` 走**全限定路径**,不经 PATH / CWD | [`process::taskkill_command`] |
//!
//! 跑法:
//!
//! ```text
//! cargo test --locked -p wlwl-std --test sr052_054_058_std_contract
//! ```
//!
//! ---
//!
//! # [SR-052] 复现:stdout 的**读端**被关掉 ⇒ 写必然失败
//!
//! ## 为什么必须起**子进程**
//!
//! `println!` / `eprintln!` 在写失败时**panic**(`failed printing to stdout: …`)
//! —— 但这个 panic 只有在**真的写不出去**的时候才发生 ⇒ 只在「标准输出的
//! 读端已经没了」的现场观察得到 ⇒ 只能在**子进程**里造。
//!
//! ⚠ **握手**(否则读数会飘):
//! 1. 子进程先 `flush()` 掉 libtest 的横幅(**管道还开着**);
//! 2. 子进程往 **stderr** 写 `ready`;
//! 3. 父进程读到 `ready` ⇒ **这时**才关掉子进程 stdout 的**读端**;
//! 4. 父进程往子进程 stdin 写 `go` ⇒ 子进程开始写 ⇒ 写必然失败。
//!
//! ⇒ 「写」这一步**严格**发生在「读端已关」之后 ⇒ 读数确定。
//!
//! ## 为什么子进程要 `--nocapture`
//!
//! libtest 默认会**捕获**测试里的 `println!`(在 Rust 层换 sink,不是换 fd)
//! ⇒ 被捕获的输出**不会**真的写进管道 ⇒ 缺陷就复现不出来。`--nocapture`
//! 让 `println!` 直达 fd 1 ⇒ 修复前的那条路径**真的**写到断掉的管道上。
//!
//! ## 修复前 / 修复后的读数
//!
//! | | 子进程 stderr | 子进程退出码 |
//! |---|---|---|
//! | 修复前(`println!`) | `panicked at …: failed printing to stdout: …` + `CHILD: PANICKED` | `42` |
//! | 修复后(显式 `write!` + `E0060`) | `CHILD: DIAG:E0060` | `0` |

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

use wlwl_error::{ErrorCode, Location, WlwlDiagnostic, WlwlError};
use wlwl_std::{Outcome, StdCtx, StdHost, Value};

// ── 一个够用的宿主 ──────────────────────────────────────────────────────
//
// `std.io` / `std.regex` 的这些成员只需要 `diag`;形状照
// `crates/wlwl-std/src/io.rs` 里那个 `NullHost`。

/// 一个够用的宿主:这些成员只需要 `diag`。
struct NullHost;

impl StdHost for NullHost {
    fn ctx(&mut self) -> &mut StdCtx {
        // 本文件用到的成员都不读 ctx;这个 panic 是**故意的** ——
        // 它把「不经宿主取上下文」变成可执行的断言。
        panic!("these members must not touch StdCtx")
    }

    fn call(&mut self, _f: &Value, _args: Vec<Value>, _name: &str) -> Result<Outcome, WlwlError> {
        panic!("these members must not call back into the host")
    }

    fn diag(&mut self, code: ErrorCode, message: String) -> WlwlError {
        WlwlDiagnostic::new(code, message, Location::point("<sr052-contract>", 0, 0)).into()
    }
}

// ── SR-052:stdout 的读端被关掉 ──────────────────────────────────────────

/// 子进程的环境变量:设了它 ⇒ 本进程扮演「stdout 已断」的子进程。
const CHILD_ENV: &str = "WLWL_SR052_STDOUT_CHILD";

/// 子进程里那条用例的名字(父进程用 `--exact` 精确点它)。
const CHILD_TEST: &str = "sr052_child_prints_into_a_closed_stdout";

/// 子进程:stdout 的**读端**已经被父进程关掉 ⇒ 写必然失败。
///
/// ⚠ 单独跑这条用例时(没有环境变量)它**立刻返回** —— 真正的断言在父进程
///   那条 [`sr052_a_closed_stdout_produces_a_diagnostic_instead_of_a_panic`]。
#[test]
fn sr052_child_prints_into_a_closed_stdout() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    // ⚠ **先把 libtest 的横幅刷出去**(此刻管道还开着)⇒ 后面那次写失败
    //   **只**可能来自本用例自己的那次 `PRINT`。
    std::io::stdout().flush().ok();
    // 告诉父进程「我起来了」。
    eprintln!("ready");
    // 等父进程把 stdout 的读端关掉。
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        eprintln!("CHILD: stdin-broken");
        std::process::exit(3);
    }
    // ⚠ 此刻 stdout 的读端**已经**没了 ⇒ 写必然失败。
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wlwl_std::io::std_print(&mut NullHost, vec![Value::String("boom".into())])
    }));
    match outcome {
        Ok(Ok(_)) => {
            // ⚠ 写**成功**了 ⇒ 管道其实还通着 ⇒ 复现没成立(环境不对)。
            eprintln!("CHILD: no-error");
            std::process::exit(4);
        }
        Ok(Err(e)) => {
            // ✅ 修复后走这一支:失败变成一条**诊断**,不是 panic。
            eprintln!("CHILD: DIAG:{}", e.diagnostic().code.as_str());
            eprintln!("CHILD: MSG:{}", e.diagnostic().message);
            std::process::exit(0);
        }
        Err(_) => {
            // ❌ 修复前走这一支:`println!` 写失败 ⇒ panic。
            eprintln!("CHILD: PANICKED");
            std::process::exit(42);
        }
    }
}

/// 起一个子进程,关掉它 stdout 的读端,让它去写 —— 返回 `(退出码, stderr)`。
fn child_with_closed_stdout() -> (i32, String) {
    let exe = std::env::current_exe().expect("this test binary's own path");
    let mut child = Command::new(exe)
        .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child test binary must start");
    let mut stdin = child.stdin.take().expect("stdin");
    let mut stderr = BufReader::new(child.stderr.take().expect("stderr"));
    // ⚠ **等子进程说「我起来了」** —— 此刻它的 stdout 横幅已经刷进管道
    //   (管道还开着)⇒ 下面关掉读端之后,任何一次写都必然失败。
    let mut ready = String::new();
    stderr
        .read_line(&mut ready)
        .expect("the child must announce readiness");
    assert!(
        ready.contains("ready"),
        "unexpected child handshake: {ready:?}"
    );
    // ⚠ **现在**才关掉 stdout 的读端 —— 这就是「管道被关闭」的现场。
    drop(child.stdout.take());
    // 放行:子进程开始写。
    let _ = stdin.write_all(b"go\n");
    let _ = stdin.flush();
    drop(stdin);
    let mut err = String::new();
    let _ = stderr.read_to_string(&mut err);
    let status = child.wait().expect("the child must exit");
    let code = status.code().unwrap_or(-1);
    (code, err)
}

/// ✅ **主守卫**:stdout 的读端被关掉 ⇒ `PRINT` **不 panic**,而是产一条
/// `E0060` 诊断。
///
/// ⚠ **负向验证**:把 `io.rs` 的 `std_print` 改回 `println!` ⇒ 子进程 panic
///   ⇒ stderr 出现 `CHILD: PANICKED`、退出码 `42` ⇒ 本用例**必红**。
#[test]
fn sr052_a_closed_stdout_produces_a_diagnostic_instead_of_a_panic() {
    let (code, err) = child_with_closed_stdout();

    assert!(
        !err.contains("CHILD: PANICKED"),
        "PRINT must not panic when stdout is closed (SR-052). Child stderr:\n{err}"
    );
    assert!(
        !err.contains("panicked at"),
        "no panic may escape the PRINT member (SR-052). Child stderr:\n{err}"
    );
    assert!(
        err.contains("CHILD: DIAG:E0060"),
        "the write failure must surface as an E0060 diagnostic (SR-052). Child stderr:\n{err}"
    );
    assert!(
        err.contains("PRINT: failed to write to stdout"),
        "the diagnostic must name the member and the stream. Child stderr:\n{err}"
    );
    assert_eq!(
        code, 0,
        "the child must report the diagnostic and exit cleanly (got {code}). Child stderr:\n{err}"
    );
}

/// ✅ **反向守卫**:写失败**不许**被悄悄吞掉(不许「忽略」策略)。
///
/// ⚠ 这条钉的是**策略**:失败要么**报错**(`E0060`),要么**忽略**;本仓
///   选的是「报错」(依据见 `io.rs` 的模块文档)。若哪天裁决改成「忽略」,
///   这条用例**必须**跟着改 —— 它就是那道「不许悄悄吞掉」的闸。
#[test]
fn sr052_a_write_failure_is_never_silently_ignored() {
    let (_, err) = child_with_closed_stdout();
    assert!(
        err.contains("CHILD: DIAG:E0060") || err.contains("CHILD: PANICKED"),
        "the child must report *something* about the failed write. Child stderr:\n{err}"
    );
    assert!(
        !err.contains("CHILD: no-error"),
        "the write must NOT have succeeded — the reproduction did not hold. Child stderr:\n{err}"
    );
}

// ── SR-054:主串只物化一次 ──────────────────────────────────────────────

/// 跑一段 std 成员调用,返回**主串 → `Vec<char>` 的物化次数**。
///
/// ⚠ 计量点是**结构内部**的唯一物化点(`regex::materialize_subject`)⇒
///   计数是**实现事实**,不是从外面猜的(语言核心册 §18.5.2 的三条硬要求:
///   不用墙钟比值 / 计量点收在被测结构内部 / 带下界断言)。
fn materializations_of(f: impl FnOnce(&mut NullHost)) -> u64 {
    wlwl_std::regex::reset_regex_work_counters();
    f(&mut NullHost);
    wlwl_std::regex::regex_work_counters().subject_materializations
}

/// ✅ **主守卫**:`RE_SEARCH` / `RE_FIND_ALL` / `RE_REPLACE` / `RE_SPLIT` 各自
/// 对主串**只物化一次**。
///
/// ⚠ **负向验证**:把 `find` / `find_all` 改回收 `&str`(内部再物化一次)⇒
///   四个读数全变成 **2** ⇒ 本用例**必红**。
#[test]
fn sr054_the_subject_is_materialized_exactly_once() {
    let mut host = NullHost;
    let handle = wlwl_std::regex::re(&mut host, vec![Value::String("a+".into())])
        .expect("RE compiles")
        .value;
    let subject = Value::String("aaa".into());
    let replacement = Value::String("X".into());

    let search = materializations_of(|h| {
        let _ = wlwl_std::regex::re_search(h, vec![handle.clone(), subject.clone()]);
    });
    let find_all = materializations_of(|h| {
        let _ = wlwl_std::regex::re_find_all(h, vec![handle.clone(), subject.clone()]);
    });
    let replace = materializations_of(|h| {
        let _ = wlwl_std::regex::re_replace(
            h,
            vec![handle.clone(), subject.clone(), replacement.clone()],
        );
    });
    let split = materializations_of(|h| {
        let _ = wlwl_std::regex::re_split(h, vec![handle.clone(), subject.clone()]);
    });

    for (label, count) in [
        ("RE_SEARCH", search),
        ("RE_FIND_ALL", find_all),
        ("RE_REPLACE", replace),
        ("RE_SPLIT", split),
    ] {
        assert_eq!(
            count, 1,
            "{label} must materialize the subject exactly once (SR-054), got {count}"
        );
        // ⚠ **下界断言**(§18.5.2 的纪律):计量点真被走到了。
        assert!(count > 0, "{label} must be counted at all (SR-054)");
    }
}

/// ✅ **反向守卫**:没调成员 ⇒ 计数**是 0** ⇒ 证明计数器**真的在数**。
///
/// ⚠ 没有这一条,「计数器恒等于 1」也会让上面那条**假绿**。
#[test]
fn sr054_the_materialization_counter_is_wired() {
    let count = materializations_of(|_| {});
    assert_eq!(
        count, 0,
        "no member call means no materialization (SR-054), got {count}"
    );
}

/// ✅ **结构守卫**:`find` / `find_all` **必须收 `&[char]`**。
///
/// ⚠ 计数点只数「**经过测量点**的物化」⇒ 一个**绕开**测量点的二次收集
///   (例如在 `find` 内部重新 `text.chars().collect()`)计数是看不见的。
///   ⇒ 「**缺陷形态**」由**签名**挡住:`find` / `find_all` 收 `&[char]`
///   ⇒ 它们**在类型上**就拿不到主串的 `&str` ⇒ 内部**不可能**再收集一遍。
///   ⇒ 这一条把那条缝**钉死**(源码级断言;`regex.rs` 是本 crate 的源文件,
///   跑 `cargo test` 时它一定在)。
///
/// ⚠ **负向验证**:把 `find` / `find_all` 改回收 `&str` ⇒ 本用例**必红**
///   (签名对不上)。
#[test]
fn sr054_find_and_find_all_take_a_materialized_subject() {
    let src = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/regex.rs"),
    )
    .expect("this crate's own source must be readable");
    assert!(
        src.contains("pub fn find(prog: &Program, input: &[char], anchored: bool)"),
        "`find` must take the **already materialized** subject (`&[char]`) (SR-054)"
    );
    assert!(
        src.contains("pub fn find_all(prog: &Program, input: &[char]) -> Vec<Captures>"),
        "`find_all` must take the **already materialized** subject (`&[char]`) (SR-054)"
    );
    // ⚠ 主串 → `Vec<char>` 的**唯一**转换点(计数的落点)。
    assert_eq!(
        src.matches("fn materialize_subject(").count(),
        1,
        "there must be exactly one subject -> Vec<char> conversion point (SR-054)"
    );
}

// ── SR-058:`taskkill` 走全限定路径 ──────────────────────────────────────

/// ✅ **主守卫**:`taskkill` 必须是 `%SystemRoot%\System32\taskkill.exe`
/// **全限定路径**,不得经 PATH / CWD 解析。
///
/// ⚠ **负向验证**:把 `process.rs` 的 `taskkill_command` 改回
///   `Command::new("taskkill")` ⇒ `get_program()` 读回来的是裸名字 ⇒
///   本用例**必红**。
#[test]
fn sr058_taskkill_is_fully_qualified() {
    #[cfg(windows)]
    {
        let program = wlwl_std::process::taskkill_program()
            .expect("SystemRoot must be set on a Windows host");
        assert!(
            program.is_absolute(),
            "taskkill must be an absolute path (SR-058), got {}",
            program.display()
        );
        assert_eq!(
            program.file_name().and_then(|s| s.to_str()),
            Some("taskkill.exe"),
            "the file name must be taskkill.exe (SR-058), got {}",
            program.display()
        );
        assert_eq!(
            program
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str()),
            Some("System32"),
            "taskkill must live in System32 (SR-058), got {}",
            program.display()
        );
        let root = std::env::var_os("SystemRoot").expect("SystemRoot");
        assert!(
            program.starts_with(std::path::PathBuf::from(root)),
            "taskkill must live under %SystemRoot% (SR-058), got {}",
            program.display()
        );
        assert!(
            program.is_file(),
            "the fully-qualified taskkill must really exist (SR-058): {}",
            program.display()
        );

        // ⚠ **真正交给操作系统**的那个程序路径 —— 退化回裸 `"taskkill"`
        //   ⇒ 这里读到的就是 `taskkill` ⇒ 断言**必红**。
        let cmd = wlwl_std::process::taskkill_command(4242)
            .expect("the taskkill command must be buildable");
        assert_eq!(
            cmd.get_program(),
            program.as_os_str(),
            "the spawned program must be the fully-qualified taskkill (SR-058), got {:?}",
            cmd.get_program()
        );
        assert!(
            std::path::Path::new(cmd.get_program()).is_absolute(),
            "the spawned program must not be resolved via PATH / CWD (SR-058), got {:?}",
            cmd.get_program()
        );
    }
    #[cfg(not(windows))]
    {
        // POSIX 侧**没有** `taskkill`(标准库册 §19.3:那边走 `killpg`)
        // ⇒ 这条契约在 POSIX 上不适用。但**形状**仍要成立:要么没有
        // `SystemRoot`(⇒ 没有全限定路径),要么有就必须是绝对路径。
        match wlwl_std::process::taskkill_program() {
            None => assert!(
                std::env::var_os("SystemRoot").is_none(),
                "SystemRoot is set but no taskkill path was built (SR-058)"
            ),
            Some(p) => assert!(
                p.is_absolute(),
                "the taskkill path must be absolute (SR-058), got {}",
                p.display()
            ),
        }
    }
}
