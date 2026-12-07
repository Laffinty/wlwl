//! [SR-059] 扩展成员的 `ERR` 载荷形状 —— **契约测试**。
//!
//! # 这个文件钉什么
//!
//! **宿主自造**的 `ERR` 载荷必须是 `{kind, op, reason}` **字典**（与 std 全域
//! 同形：`std.fs` 的 `FsError` / `std.net` 的 `HttpError` / …），**不是**字符串。
//!
//! | 用例 | 钉的是 |
//! |---|---|
//! | `t1_*` | 扩展**没交载荷** ⇒ `ERR` 载荷是**字典**、三个字段齐全、`kind == "ExtensionError"`、`op` 是限定名、`reason` 是人读散文 |
//! | `t2_*` | 扩展交了载荷但**返回码非零且没给 `err`** ⇒ 同一形状（`kind` 也是 `ExtensionError`） |
//! | `t3_*` | 扩展**自己**交的 `{"err": {...}}` ⇒ 载荷**原样透传**（`kind` 是扩展自己的家族名，宿主**不改写**） |
//!
//! # 为什么走「真的加载」这条路
//!
//! ⚠ 载荷形状是**宿主在动态库边界上造出来的** ⇒ 只在**真的加载**一个扩展
//! 之后才观察得到 ⇒ 本文件在测试运行时用 `rustc` 把一份**最小扩展源码**编成
//! cdylib（`--crate-type cdylib`）⇒ 需要 `rustc` 在 PATH 上（跑 `cargo test`
//! 的环境里本来就有）。
//!
//! 临时产物落在 `std::env::temp_dir()` ⇒ **仓内不留任何临时文件**。
//!
//! # 这份最小扩展长什么样
//!
//! 它按 `impl/crates/wlwl-ext/include/wlwl_ext.h` 的契约实现（布局逐字照
//! `impl/crates/wlwl-ext/src/abi.rs` 的 Rust 侧镜像）：
//! - 命名空间 `"sr059demo"`；
//! - 成员 `nopayload`（返回码非零、**不写** `out_json`）、
//!   `nopayload0`（返回码零、同样**不写**）、
//!   `coded`（写了 `{"value": 1}` 但返回码非零、**没给** `err`）、
//!   `ownerr`（给了 `{"err": {"kind": "DemoError", ...}}`）。
//!
//! ⚠ 「Rust 里带裸指针的 `static` 不是 `Sync`」⇒ 用 `#[repr(transparent)]` 的
//! `SyncCell` 包一层（地址不变 ⇒ 导出的符号仍指向结构体本身）。

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;

use wlwl_ext::{ExtLoadRequest, ExtRegistry};
use wlwl_value::{Outcome, Value};

// ── 最小扩展的源码 ─────────────────────────────────────────────────────

/// 扩展源码模板。
///
/// ⚠ 占位符用 `@...@` 而不是 `{}`/`format!` —— 这段源码里**到处**是
/// 花括号（结构体字面量），用 `format!` 得处处转义 ⇒ 一个漏掉就是编译错。
const EXT_SOURCE: &str = r#"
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

/// 交一块**用宿主分配器**分配的内存(跨 CRT 的关键:不能用扩展自己的分配器)。
unsafe fn emit(ctx: *mut Ctx, out_json: *mut *mut c_char, body: &str) -> i32 {
    let Some(alloc) = (*ctx).host.as_ref().and_then(|h| h.alloc) else {
        return 1;
    };
    let bytes = body.as_bytes();
    let buf = alloc(bytes.len() as u32 + 1);
    if buf.is_null() {
        return 1;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, bytes.len());
    *((buf as *mut u8).add(bytes.len())) = 0;
    *out_json = buf as *mut c_char;
    0
}

/// 返回码非零 + **不写** `out_json` ⇒ 宿主收到「没有载荷」。
unsafe extern "system" fn nopayload_call(
    _ctx: *mut Ctx,
    _args_json: *const c_char,
    _out_json: *mut *mut c_char,
) -> i32 {
    3
}

/// 返回码零 + **不写** `out_json` ⇒ 宿主同样收到「没有载荷」。
unsafe extern "system" fn nopayload0_call(
    _ctx: *mut Ctx,
    _args_json: *const c_char,
    _out_json: *mut *mut c_char,
) -> i32 {
    0
}

/// 写了 `{"value": 1}` 但返回码非零、且**没给** `err` ⇒ 宿主自己造 ERR。
unsafe extern "system" fn coded_call(
    ctx: *mut Ctx,
    _args_json: *const c_char,
    out_json: *mut *mut c_char,
) -> i32 {
    unsafe {
        emit(ctx, out_json, "{\"value\": 1}")
    };
    7
}

/// 给了 `{"err": {...}}` ⇒ 扩展自己的失败载荷（原样透传）。
unsafe extern "system" fn ownerr_call(
    ctx: *mut Ctx,
    _args_json: *const c_char,
    out_json: *mut *mut c_char,
) -> i32 {
    unsafe {
        emit(
            ctx,
            out_json,
            "{\"err\": {\"kind\": \"DemoError\", \"op\": \"OWN_FAIL\", \"reason\": \"the extension said no\"}}",
        )
    }
}

/// 裸指针 ⇒ 不是 `Sync` ⇒ 不能直接当 `static`。
#[repr(transparent)]
pub struct SyncCell<T>(std::cell::UnsafeCell<T>);
unsafe impl<T> Sync for SyncCell<T> {}

static MEMBERS: SyncCell<[Member; 4]> = SyncCell(std::cell::UnsafeCell::new([
    Member {
        name: c"nopayload".as_ptr(),
        arity_min: 0,
        arity_max: 0,
        call: Some(nopayload_call),
    },
    Member {
        name: c"nopayload0".as_ptr(),
        arity_min: 0,
        arity_max: 0,
        call: Some(nopayload0_call),
    },
    Member {
        name: c"coded".as_ptr(),
        arity_min: 0,
        arity_max: 0,
        call: Some(coded_call),
    },
    Member {
        name: c"ownerr".as_ptr(),
        arity_min: 0,
        arity_max: 0,
        call: Some(ownerr_call),
    },
]));

static NAMESPACES: SyncCell<[Ns; 1]> = SyncCell(std::cell::UnsafeCell::new([Ns {
    path: c"sr059demo".as_ptr(),
    member_count: 4,
    members: &MEMBERS as *const SyncCell<[Member; 4]> as *const [Member; 4] as *const Member,
}]));

#[no_mangle]
pub static wlwl_ext_v1: SyncCell<V1> = SyncCell(std::cell::UnsafeCell::new(V1 {
    abi_version: 1,
    struct_size: std::mem::size_of::<V1>() as u32,
    host_version: c"wlwl-ext-sr059-contract 1.0".as_ptr(),
    ns_count: 1,
    namespaces: &NAMESPACES as *const SyncCell<[Ns; 1]> as *const [Ns; 1] as *const Ns,
    host: std::ptr::null_mut(),
}));
"#;

/// 扩展声明的命名空间。
const NS_PATH: &str = "sr059demo";

// ── 编扩展 ─────────────────────────────────────────────────────────────

/// 动态库的文件名(平台差异)。
fn dll_file_name() -> String {
    #[cfg(windows)]
    {
        "wlwl_ext_sr059.dll".to_string()
    }
    #[cfg(unix)]
    {
        "libwlwl_ext_sr059.so".to_string()
    }
}

/// 用 `rustc` 把最小扩展编成动态库,返回**绝对**路径。
fn build_extension() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wlwl_ext_sr059_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir for the test extension");
    let src = dir.join("ext.rs");
    std::fs::write(&src, EXT_SOURCE).expect("write the test extension source");
    let out = dir.join(dll_file_name());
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

/// 各用例只编一次(测试是并行跑的 ⇒ 用 `OnceLock` 收口)。
fn extension() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(build_extension).clone()
}

/// 加载测试扩展 ⇒ 运行期注册表。
fn registry() -> Rc<ExtRegistry> {
    let path = extension();
    let req = ExtLoadRequest {
        path,
        expected_sha256: None,
        reserved_namespaces: Vec::new(),
    };
    let loaded = wlwl_ext::load_extension(&req).expect("the test extension must load");
    loaded.registry
}

/// 调一个扩展成员 ⇒ 它的返回值。
fn call(registry: &ExtRegistry, member: &str) -> Outcome {
    let m = registry
        .member(NS_PATH, member)
        .unwrap_or_else(|| panic!("the extension must declare the member '{member}'"));
    (m.call)(Vec::new())
        .unwrap_or_else(|e| panic!("calling '{member}' must not be a hard error: {e}"))
}

// ── 载荷检查 ───────────────────────────────────────────────────────────

/// `ERR` 值的载荷 ⇒ `(字段名, 字段值)` 的有序表。
///
/// ⚠ 载荷**必须**是字典 —— 字符串载荷（SR-059 修掉的旧形态）在这里直接
/// **报错**（而不是「字段缺失」）。
fn err_fields(outcome: &Outcome) -> Vec<(String, String)> {
    let Value::Err(payload) = &outcome.value else {
        panic!(
            "the member must return an ERR value, got {:?}",
            outcome.value
        );
    };
    let Value::Dict(_) = &**payload else {
        panic!(
            "the ERR payload must be a **dict** ({{kind, op, reason}}), got {:?} \
             (a string payload is the SR-059 defect)",
            **payload
        );
    };
    payload
        .as_dict_entries()
        .expect("the ERR payload must be a dict")
        .iter()
        .map(|(k, v)| {
            let Value::String(key) = k else {
                panic!("the ERR payload's keys must be strings, got {k:?}");
            };
            let Value::String(val) = v else {
                panic!("the ERR payload's values must be strings, got {v:?}");
            };
            (key.clone(), val.clone())
        })
        .collect()
}

/// 取一个字段。
fn field(outcome: &Outcome, name: &str) -> Option<String> {
    err_fields(outcome)
        .into_iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v)
}

// ── T1:扩展没交载荷 ⇒ 载荷是 `{kind, op, reason}` 字典 ──────────────────

/// 扩展**没交载荷**（返回码非零）⇒ `ERR` 载荷是**字典**，不是字符串。
#[test]
fn t1_no_payload_yields_a_dict_err_payload() {
    let registry = registry();
    let out = call(&registry, "nopayload");

    // ⚠ 这条断言就是 SR-059 的**判别式**：载荷是字符串 ⇒ 这里直接炸。
    let fields = err_fields(&out);
    assert_eq!(
        fields.len(),
        3,
        "the ERR payload must carry exactly {{kind, op, reason}}, got {fields:?}"
    );
    assert_eq!(
        field(&out, "kind").as_deref(),
        Some("ExtensionError"),
        "the host-made ERR must name its family (PascalCase, like std's FsError)"
    );
    assert_eq!(
        field(&out, "op").as_deref(),
        Some(format!("{NS_PATH}:nopayload").as_str()),
        "the `op` field must name the failing member by its runtime dispatch key"
    );
    let reason = field(&out, "reason").unwrap_or_default();
    assert!(
        reason.contains("no payload") && reason.contains('3'),
        "the `reason` field must be human-readable prose naming the failure and the code: {reason:?}"
    );
}

/// 返回码**是零**但扩展仍没写载荷 ⇒ 载荷**同样**是 `{kind, op, reason}`。
///
/// ⚠ 这条钉的是「有没有载荷」是判据，**不是**返回码 —— 返回码零 + 没载荷
/// 同样是宿主自造的失败。
#[test]
fn t1_no_payload_with_a_zero_code_yields_the_same_dict_shape() {
    let registry = registry();
    let out = call(&registry, "nopayload0");

    let fields = err_fields(&out);
    assert_eq!(
        fields.len(),
        3,
        "the ERR payload must carry exactly {{kind, op, reason}}, got {fields:?}"
    );
    assert_eq!(
        field(&out, "kind").as_deref(),
        Some("ExtensionError"),
        "the host-made ERR must name its family"
    );
    assert_eq!(
        field(&out, "op").as_deref(),
        Some(format!("{NS_PATH}:nopayload0").as_str()),
        "the `op` field must name the failing member"
    );
    let reason = field(&out, "reason").unwrap_or_default();
    assert!(
        reason.contains("no payload") && reason.contains('0'),
        "the `reason` field must name the failure and the code: {reason:?}"
    );
}

// ── T2:扩展报了非零码但没给 `err` ⇒ 同一形状 ──────────────────────────

/// 扩展交了载荷、返回码非零、但**没给** `err` ⇒ 宿主自造的 `ERR` 载荷与
/// T1 **同形**（`kind` 也是 `ExtensionError`，不是别的家族名）。
#[test]
fn t2_nonzero_code_without_an_err_payload_yields_the_same_dict_shape() {
    let registry = registry();
    let out = call(&registry, "coded");

    let fields = err_fields(&out);
    assert_eq!(
        fields.len(),
        3,
        "the ERR payload must carry exactly {{kind, op, reason}}, got {fields:?}"
    );
    assert_eq!(
        field(&out, "kind").as_deref(),
        Some("ExtensionError"),
        "the host-made ERR must name its family (PascalCase, like std's FsError)"
    );
    assert_eq!(
        field(&out, "op").as_deref(),
        Some(format!("{NS_PATH}:coded").as_str()),
        "the `op` field must name the failing member"
    );
    let reason = field(&out, "reason").unwrap_or_default();
    assert!(
        reason.contains('7'),
        "the `reason` field must name the extension's return code: {reason:?}"
    );
}

// ── T3:扩展自己的 `err` 载荷 ⇒ 原样透传 ────────────────────────────────

/// 扩展**自己**交的 `{"err": {...}}` ⇒ 载荷**原样透传**：它的 `kind` 是扩展
/// 自己的家族名（`DemoError`），宿主**不改写**成 `ExtensionError`。
///
/// ⚠ 这条是**反向守卫**：把宿主改写成「一律 `ExtensionError`」⇒ 本用例必红。
#[test]
fn t3_an_extension_supplied_err_payload_is_passed_through_verbatim() {
    let registry = registry();
    let out = call(&registry, "ownerr");

    assert_eq!(
        field(&out, "kind").as_deref(),
        Some("DemoError"),
        "the host must NOT rewrite the extension's own error family"
    );
    assert_eq!(
        field(&out, "op").as_deref(),
        Some("OWN_FAIL"),
        "the extension's own `op` must be passed through verbatim"
    );
    assert_eq!(
        field(&out, "reason").as_deref(),
        Some("the extension said no"),
        "the extension's own `reason` must be passed through verbatim"
    );
}
