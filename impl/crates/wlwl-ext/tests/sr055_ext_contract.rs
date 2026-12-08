//! [SR-055] 扩展命名空间内的**重名成员** —— **契约测试**。
//!
//! # 这个文件钉什么
//!
//! 同一个扩展里**声明了两次同一个成员名** ⇒ **契约错误**(加载失败),
//! **不是**「后者静默顶掉前者」。
//!
//! | 用例 | 钉的是 |
//! |---|---|
//! | `t1_*` | 重名成员 ⇒ `ExtLoadError::Contract` ⇒ 错误文案点名命名空间与成员名 |
//! | `t2_*` | **不重名**的成员表**照常加载**(守卫不许变成「一律拒收」) |
//!
//! # 为什么这是缺陷
//!
//! `registry.rs` 里 `members.insert(name, member)` **不看返回值** ⇒ `HashMap`
//! 悄悄把前一个**同名**成员顶掉 ⇒
//!
//! - 扩展里那个成员**永远调不到**(派发键 `<ns>:<name>` 指向的是**后**一个);
//! - 而宿主**一声不吭** —— 加载**成功**。
//!
//! ⚠ **行为不对等**:同一个扩展里声明了两次同一个**命名空间**
//!   **本来就报错**(`ExtLoadError::NamespaceDuplicate`)⇒ 成员重名却沉默
//!   ⇒ 一处报错、一处覆盖 ⇒ 这里补成同样报错。
//!
//! ⚠ **零新增 E/W 诊断码**:宿主侧加载失败走 `ExtLoadError`(调用方打
//!   stderr 一行 + **非零退出码**),**不是**语言诊断 ⇒ 用**既有**的
//!   `Contract` 变体。
//!
//! # 为什么走「真的加载」这条路
//!
//! ⚠ 重名判定发生在**宿主装配运行期注册表**的那一步 ⇒ 只在**真的加载**一个
//!   扩展之后才观察得到 ⇒ 本文件在测试运行时用 `rustc` 把一份**最小扩展
//!   源码**编成 cdylib(`--crate-type cdylib`)⇒ 需要 `rustc` 在 PATH 上
//!   (跑 `cargo test` 的环境里本来就有)。
//!
//! 临时产物落在 `std::env::temp_dir()` ⇒ **仓内不留任何临时文件**。
//!
//! # 这份最小扩展长什么样
//!
//! 它按 `impl/crates/wlwl-ext/include/wlwl_ext.h` 的契约实现(布局逐字照
//! `impl/crates/wlwl-ext/src/abi.rs` 的 Rust 侧镜像):
//! - 命名空间 `"sr055ok"`:`alpha` + `beta`(**不重名**);
//! - 命名空间 `"sr055dup"`:`alpha` + `beta` + **又一个 `alpha`**(重名)。
//!
//! ⚠ 「Rust 里带裸指针的 `static` 不是 `Sync`」⇒ 用 `#[repr(transparent)]` 的
//!   `SyncCell` 包一层(地址不变 ⇒ 导出的符号仍指向结构体本身)。

use std::path::PathBuf;
use std::sync::OnceLock;

use wlwl_ext::{ExtLoadError, ExtLoadRequest, ExtRegistry};

// ── 最小扩展的源码 ─────────────────────────────────────────────────────

/// 扩展源码模板。
///
/// ⚠ 占位符用 `{{...}}` 而不是 `{}`/`format!` —— 这段源码里**到处**是
/// 花括号(结构体字面量),用 `format!` 得处处转义 ⇒ 一个漏掉就是编译错。
const EXT_TEMPLATE: &str = r#"
use std::ffi::{c_char, c_void};

#[repr(C)]
pub struct Host {
    pub alloc: Option<unsafe extern "system" fn(u32) -> *mut c_void>,
    pub free: Option<unsafe extern "system" fn(*mut c_void)>,
    pub report: Option<unsafe extern "system" fn(*mut c_void, *const c_char, *const c_char)>,
    pub await_ready: Option<unsafe extern "system" fn(*mut c_void, u32, u32) -> i32>,
}

#[repr(C)]
pub struct Ctx {
    pub host: *const Host,
    pub member: *const c_char,
}

#[repr(C)]
pub struct Member {
    pub name: *const c_char,
    pub arity_min: u32,
    pub arity_max: u32,
    pub call: Option<unsafe extern "system" fn(*mut Ctx, *const c_char, *mut *mut c_char) -> i32>,
}

#[repr(C)]
pub struct Ns {
    pub path: *const c_char,
    pub member_count: u32,
    pub members: *const Member,
}

#[repr(C)]
pub struct V1 {
    pub abi_version: u32,
    pub struct_size: u32,
    pub host_version: *const c_char,
    pub ns_count: u32,
    pub namespaces: *const Ns,
    pub host: *mut Host,
}

/// 一个什么都不做的成员。
unsafe extern "system" fn noop_call(
    _ctx: *mut Ctx,
    _args_json: *const c_char,
    _out_json: *mut *mut c_char,
) -> i32 {
    0
}

/// 裸指针 ⇒ 不是 `Sync` ⇒ 不能直接当 `static`。
#[repr(transparent)]
pub struct SyncCell<T>(std::cell::UnsafeCell<T>);
unsafe impl<T> Sync for SyncCell<T> {}

{{MEMBERS}}

static NAMESPACES: SyncCell<[Ns; 1]> = SyncCell(std::cell::UnsafeCell::new([Ns {
    path: c"{{NS}}".as_ptr(),
    member_count: {{COUNT}},
    members: &MEMBERS as *const SyncCell<[Member; {{COUNT}}]> as *const [Member; {{COUNT}}] as *const Member,
}]));

#[no_mangle]
pub static wlwl_ext_v1: SyncCell<V1> = SyncCell(std::cell::UnsafeCell::new(V1 {
    abi_version: 1,
    struct_size: std::mem::size_of::<V1>() as u32,
    host_version: c"wlwl-ext-sr055-contract 1.0".as_ptr(),
    ns_count: 1,
    namespaces: &NAMESPACES as *const SyncCell<[Ns; 1]> as *const [Ns; 1] as *const Ns,
    host: std::ptr::null_mut(),
}));
"#;

/// 成员表条目(两个成员名不同)。
const MEMBERS_OK: &str = r#"
static MEMBERS: SyncCell<[Member; 2]> = SyncCell(std::cell::UnsafeCell::new([
    Member {
        name: c"alpha".as_ptr(),
        arity_min: 0,
        arity_max: 0,
        call: Some(noop_call),
    },
    Member {
        name: c"beta".as_ptr(),
        arity_min: 0,
        arity_max: 0,
        call: Some(noop_call),
    },
]));
"#;

/// 成员表条目(**`alpha` 出现两次** —— SR-055 的现场)。
const MEMBERS_DUP: &str = r#"
static MEMBERS: SyncCell<[Member; 3]> = SyncCell(std::cell::UnsafeCell::new([
    Member {
        name: c"alpha".as_ptr(),
        arity_min: 0,
        arity_max: 0,
        call: Some(noop_call),
    },
    Member {
        name: c"beta".as_ptr(),
        arity_min: 0,
        arity_max: 0,
        call: Some(noop_call),
    },
    // ⚠ **重名**:与第一个 `alpha` 同名。
    Member {
        name: c"alpha".as_ptr(),
        arity_min: 0,
        arity_max: 0,
        call: Some(noop_call),
    },
]));
"#;

/// 拼一份扩展源码。
fn source(ns: &str, members: &str, count: usize) -> String {
    EXT_TEMPLATE
        .replace("{{NS}}", ns)
        .replace("{{COUNT}}", &count.to_string())
        .replace("{{MEMBERS}}", members)
}

// ── 编扩展 ─────────────────────────────────────────────────────────────

/// 动态库的文件名(平台差异)。
fn dll_file_name(tag: &str) -> String {
    #[cfg(windows)]
    {
        format!("wlwl_ext_sr055_{tag}.dll")
    }
    #[cfg(unix)]
    {
        format!("libwlwl_ext_sr055_{tag}.so")
    }
}

/// 用 `rustc` 把最小扩展编成动态库,返回**绝对**路径。
fn build_extension(tag: &str, ns: &str, members: &str, count: usize) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wlwl_ext_sr055_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir for the test extension");
    let src = dir.join(format!("ext_{tag}.rs"));
    std::fs::write(&src, source(ns, members, count)).expect("write the test extension source");
    let out = dir.join(dll_file_name(tag));
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let status = std::process::Command::new(&rustc)
        .args(["--edition", "2021", "--crate-type", "cdylib", "-O"])
        .arg("-o")
        .arg(&out)
        .arg(&src)
        .status()
        .unwrap_or_else(|e| {
            panic!(
                "cannot run `{}` to build the test extension (needed by this contract): {e}",
                rustc
            )
        });
    assert!(
        status.success(),
        "the test extension must compile with `{rustc}`"
    );
    assert!(
        out.is_file(),
        "the test extension must exist: {}",
        out.display()
    );
    out
}

/// **重名**的那份扩展(编一次;测试是并行跑的 ⇒ 用 `OnceLock` 收口)。
fn dup_extension() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| build_extension("dup", "sr055dup", MEMBERS_DUP, 3))
        .clone()
}

/// **不重名**的那份扩展。
fn ok_extension() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| build_extension("ok", "sr055ok", MEMBERS_OK, 2))
        .clone()
}

/// 加载一个扩展。
fn load(path: PathBuf) -> Result<wlwl_ext::LoadedExtension, ExtLoadError> {
    let req = ExtLoadRequest {
        path,
        expected_sha256: None,
        reserved_namespaces: Vec::new(),
    };
    wlwl_ext::load_extension(&req)
}

// ── T1:重名成员 ⇒ 契约错误 ─────────────────────────────────────────────

/// 扩展在**同一个命名空间**里声明了两次 `alpha` ⇒ **契约错误**。
///
/// ⚠ **负向验证**:把 `registry.rs` 里那段 `members.insert(...)` 改回
///   「不看返回值」⇒ 加载**成功**、重名的 `alpha` 被静默顶掉 ⇒ 本用例
///   **必红**(`expect_err` 拿到的是 `Ok`)。
#[test]
fn t1_a_duplicate_member_name_is_a_contract_error() {
    let err = load(dup_extension()).expect_err("a duplicate member name must be rejected");

    // ⚠ 必须是**契约错误**(既有变体;零新增诊断码)。
    assert!(
        matches!(err, ExtLoadError::Contract(_)),
        "the duplicate member must be reported as a contract error, got {err:?}"
    );

    // 错误文案必须**点名**命名空间与成员名 —— 「有个东西冲突了」不够。
    let msg = err.message();
    assert!(
        msg.contains("sr055dup"),
        "the error must name the namespace, got: {msg}"
    );
    assert!(
        msg.contains("alpha"),
        "the error must name the duplicate member, got: {msg}"
    );
    assert!(
        msg.contains("more than once"),
        "the error must say the member is declared twice, got: {msg}"
    );
}

/// **行为对等**:重名**命名空间**早就报错 ⇒ 重名**成员**现在也报错。
///
/// ⚠ 这条钉的是「两处的**形状**一样」—— 都是 `ExtLoadError` 的一个变体、
///   都让宿主侧加载失败(⇒ stderr 一行 + 非零退出码),**不是**语言诊断。
#[test]
fn t1b_a_duplicate_member_is_reported_like_a_duplicate_namespace() {
    let err = load(dup_extension()).expect_err("a duplicate member name must be rejected");
    // 宿主侧失败 ⇒ 走 `ExtLoadError` ⇒ **不是** `WlwlError`(语言诊断)。
    let msg = err.message();
    assert!(
        msg.starts_with("extension violates the ABI contract"),
        "the host-side failure must keep the existing contract-error wording, got: {msg}"
    );
}

// ── T2:不重名 ⇒ 照常加载(反向守卫) ─────────────────────────────────────

/// **不重名**的成员表**照常加载** —— 守卫不许变成「一律拒收」。
///
/// ⚠ 这条是**反向守卫**:把 `registry.rs` 的重名判定写成「只要有重名就拒」
///   (例如按**长度**判重、或误伤正常成员表)⇒ 本用例**必红**。
#[test]
fn t2_a_well_formed_member_table_still_loads() {
    let loaded = load(ok_extension()).expect("a well-formed extension must load");
    let registry: &ExtRegistry = &loaded.registry;
    let ns = registry
        .namespace("sr055ok")
        .expect("the namespace must be registered");
    assert_eq!(ns.path, "sr055ok");
    assert!(
        ns.members.contains_key("alpha"),
        "the first member must be registered, got {:?}",
        ns.members.keys().collect::<Vec<_>>()
    );
    assert!(
        ns.members.contains_key("beta"),
        "the second member must be registered, got {:?}",
        ns.members.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        ns.members.len(),
        2,
        "a well-formed member table must register exactly its two members"
    );
}
