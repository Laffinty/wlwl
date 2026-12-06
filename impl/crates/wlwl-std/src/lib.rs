//! WLWL standard library (v0.11 §10) — stdlib foundation, direct-value
//! boundary (ADR-0022).
//!
//! 自 M2 起本 crate 与 eval 之间**不再有 serde_json 转换边界**:原生函数
//! 直接收发真 [`Value`]`(含闭包),回调经 [`StdHost`] 注入,挂起
//! ([`Outcome::signal`] 携带 `Signal::Yield`)原样穿透。依赖方向单向:
//! `wlwl-eval → wlwl-value ← wlwl-std`。
//!
//! Modules exposed (dual-track, ADR-0021):
//!
//! R2 原生层(Rust 绑定表):
//!   - `wlwl:std.io`     — `PRINT`, `PRINT_ERR`, `INPUT` (§15.1)
//!   - `wlwl:std.fs`     — `READ_FILE`, `WRITE_FILE`, `EXISTS` (§15.3)
//!   - `wlwl:std.json`   — `PARSE`, `STRINGIFY` (§15.3 + E0070/E0071)
//!   - `ai`            — ASK / ASK_STREAM stubs (§15.13, Phase 4 batch 3)
//!   - `agent`         — agent-shaped helpers over the `ai` package
//!     (`TASK`, `TOOL`, `CALL_TOOL`, `MODEL`, `CONTEXT`; §15.14, Phase D3)
//!     ⚠ 两者自 v0.11.3 M8 起是**官方包**,不再走 `wlwl:std.` 前缀
//!     (`ADR-0034` D2);它们在本清单里仍以 `ai` / `agent` 为 `ModuleSpec.path`。
//!   - `wlwl:std.format` — `FORMAT` + the shared template grammar (§15.8 / §10.6, Phase B5)
//!   - `wlwl:std.encode` — `BASE64_ENCODE` / `BASE64_DECODE` / `HEX_ENCODE` /
//!     `HEX_DECODE` / `URL_ENCODE` / `URL_DECODE` (v0.11.2 M1, stdlib §11)
//!   - `wlwl:std.text` — `TO_UPPER` / `TO_LOWER` / `NFC` / `NFD` / `NFC_QC`
//!     (v0.11.2 M2 大小写;v0.11.3 M6 / addendum-03 规范规范化,Unicode **18.0.0**,
//!     正确性只由 `bin/norm-check` 对官方 `NormalizationTest.txt` 的**全量**
//!     自检证明)。全局内建 `UPPER` / `LOWER` **只做 ASCII**,实测
//!     `UPPER("straße")` = `STRAßE`。大小写部分走 Rust `char` 内置查表,
//!     **零 Unicode 数据文件**;规范化部分走 `unicode/norm.rs`(生成物)。
//!   - `wlwl:std.net` — `URL_PARSE` / `URL_JOIN`(v0.11.3 M6 / addendum-05
//!     W-02,RFC 3986 通用语法)。`HTTP_*` 属 W-03,形态由 `ADR-0028` 定死:
//!     **明文 HTTP only、零新增依赖、`HTTP_*` 是阻塞原语**(D1 带条件冻结)。
//!   - `wlwl:std.signal` — `ON_SIGNAL` / `STOP`(v0.12.1 W-15,需求清单 B-7):
//!     **OS 信号**登记 + **优雅停机请求**（停机序列 =
//!     **停止 accept → 等在途请求 → 落盘 → 退出**）。见 [`signal`]。
//!   - `wlwl:std.result` — `RESULT_MAP` / `AND_THEN` / `FLATTEN` / `NULL_OR`
//!     (v0.11.3 M7 / addendum-11 W-02 + W-04,R1 门面)+ `RESULT_ALL` /
//!     `RESULT_ANY`(W-04 归 R2)⇒ 本模块是**混合**模块,见 [`result`]。
//!     ⚠ 这三条 R1 的 `ERR` 分支**不在成员体内执行**(语言规范 §8.2:实参为
//!     `ERR` ⇒ 不求函数体),`OR_ELSE` / `ERR_MAP` / `ERR_OR_ELSE` 因此
//!     **不可实现** —— 依据见 `ADR-0029` D1 / D6。
//!   - `wlwl:std.sanitize` — `HTML_ESCAPE` / `HTML_UNESCAPE` / `HTML_SANITIZE`
//!     输出安全(旗舰特色功能,v0.11.3,stdlib §13)。**全员 R2、性能入契约**:
//!     转义 / 解码 / 净化都要处理文档级输入,而解释器侧字符串与数组构建超线性
//!     (D11-012/D12-009 已归档证据);实体表为 WHATWG 全表(生成器产出,
//!     见 [`sanitize`])。`HTML_SANITIZE` 随 M3 落地。
//!     [v0.11.3 M7 / addendum-13] 成员面 3 → 8:`HTML_SANITIZE_SCRIPT`(§13.4,
//!     把值加固成可安全内联的 inert 数据块)+ `CSS_ESCAPE_IDENT` /
//!     `CSS_ESCAPE_STRING` / `HTML_SANITIZE_CSS` / `HTML_SANITIZE_URL`(§13.5)。
//!
//! R1 语言层(纯 wlwl,`include_str!` 嵌入,eval 侧求值并缓存):
//!   - `wlwl:std.collection` — 集合套件(§5;M3-1 起纯 wlwl,`RANGE` 于 v0.11 M5
//!     归 R2,`MAP`/`FILTER`/`CHUNK`/`WINDOW` 于 v0.11.3 M5 L0-A-2 归 R2,
//!     `ENUMERATE`/`ZIP`/`UNIQ`/`FLAT`/`JOIN` 于 L0-A-3a 归 R2
//!     → 本模块是**混合**模块(余 **17** 成员仍 R1),见 [`collection`])
//!   - `wlwl:std.str`    — string extensions (§6,5 成员:M3-2 落齐)
//!   - `wlwl:std.math`   — math basics (§7,11 成员:M3-2 落齐;`SQRT`/`POW`
//!     走注入的 R2 浮点内核,故本模块是**混合**模块)
//!     [v0.11.3 M7 / addendum-10 W-03] 成员面 32 → 40:任意精度十进制 `DECIMAL`
//!     族(§7.2,裁决见 [`math_ext`]),内核也走注入。⚠ **本族不含 `MEAN`** ——
//!     `std.collection::SUM` 加 `/` 已覆盖(`ADR-0031` D2)。
//!     [v0.11.3 M7 / addendum-10 W-04 / W-06] 再加 12 个:精确分数 `FRACTION`
//!     族(§7.3)与近似比较四成员(§7.4)。⚠ 分数的分子分母是 **i64 而非任意精度**,
//!     溢出报 `OverflowError` 而**不**让 `E0035`(会中止整个运行)冒出来。
//!     ⚠ `IS_INF` 补的是**缺口**:`==(x, x)` 对 `±inf` 为 TRUE,自等判据抓不到它。
//!   - `wlwl:std.test`   — test framework facade (§8;M3-3 混合化,R2 内核
//!     见 [`test_native`] —— 注册表 / 计时 / 测试体调用 / `EXPECT_ERR`)
//!
//! This list is **locked by a test** against [`resolve`] — a std module
//! that is reachable but unlisted is a documentation bug, and the test
//! says so out loud.

pub mod agent;
pub mod ai;
pub mod collection;
pub(crate) mod compat;
pub mod compress;
pub mod encode;
pub mod env;
pub mod format;
pub mod fs;
pub mod io;
pub mod json;
pub mod kernels;
pub mod log;
pub mod math_ext;
pub mod net;
pub mod process;
pub mod rand;
pub mod regex;
pub mod result;
pub mod sanitize;
pub mod signal;
pub mod stats;
pub mod sync;
/// \[项目扩展\] 传输层实现（`TCP_*` 成员）。**不**自成一个命名空间 ——
/// 公开面挂在 `wlwl:std.net` 上（见 `net::SPEC`），所以
/// `namespace_paths()` 不变 ⇒ 附录 A 的差异只有「`std.net` 多出 9 个成员」一行。
///
/// ⚠ `pub`（不是 `pub(crate)`）：`wlwl-eval` 的调度循环要调用
///   `tcp::take_ready()` 取就绪事件（宿主 I/O 线程不能直接碰调度器 ——
///   解释器的值模型是 `Rc`，不是 `Send`）。
pub mod tcp;
pub mod test_native;
pub mod text;
pub mod time;
pub mod unicode;

use wlwl_error::{WlwlError, WlwlResult};
use wlwl_value::type_name;

// [v0.11 M2 / ADR-0022] 调用契约单源在 wlwl-value;这里再导出保持
// `wlwl_std::StdCtx` / `StdFn` 等既有路径对 eval 与测试不变。
pub use wlwl_value::{Outcome, Signal, StdCtx, StdFn, StdHost, TestEntry, Value};

/// A std module: a stable path + a static list of (name, function)
/// pairs. The list is the contract with the eval side: the IMPORT
/// `names` field is checked against this list, and each requested
/// name is bound as a `Value::NativeFn`.
pub struct ModuleSpec {
    pub path: &'static str,
    pub functions: &'static [(&'static str, StdFn)],
}

/// R1 语言层(纯 wlwl)源码模块 —— 标准库底座 v0.11(ADR-0021)。
///
/// 源码经 `include_str!` 嵌入二进制(release 默认形态,运行时不读外部
/// 文件)。开发期可经 `--std-src <dir>` / 环境变量 `WLWL_STD_SRC` 指向
/// 源码目录覆盖加载;该通道**不得**改变任何成员的名字与语义(锁测试
/// `wlwl-cli/tests/stdlib_dual_track.rs` 守护)。
pub struct StdSource {
    pub path: &'static str,
    pub source: &'static str,
    /// 注入本模块门面的 R2 内核(标准库底座 v0.11 M3-0,ADR-0021 §层间规则)。
    ///
    /// eval 侧在求值本模块源码**之前**把它们绑进子求值器的局部环境;返回
    /// 给 `IMPORT` 方的模块 env 只收 `EXPORT` 名单,所以这些名字**不外泄**
    /// —— 门面仍是唯一对外契约层。
    ///
    /// 清单是**逐条手写**的,不引用 [`kernels::KERNELS`]:模块可以带自己的
    /// kernel(如 `std.test` 的 `_TEST` / `_EXPECT_ERR` / `_RUN_TESTS` 在
    /// `test_native.rs` 而非 `kernels.rs`),一张共表表达不了这种混合。
    /// `KERNELS` 的身份是「模块无关的共享 kernel 名册」,供守卫当基准。
    ///
    /// 为什么需要这条通道:浮点指令(`SQRT` / `POW`)纯 wlwl 表达不出来;
    /// 诊断码表同理 —— wlwl 源码无法指定原生诊断码(实测 `PANIC` → `E0100`),
    /// 而带函数名前缀的 `E0020` / `E0022` / `E0030` 只能从 Rust 侧发。
    /// 详见 [`kernels`] 的模块文档与 ADR-0021 §层间规则。
    pub kernels: &'static [(&'static str, StdFn)],
}

/// std 命名空间的实现后端(单一清单的两轨,ADR-0021 §分发)。
#[derive(Clone, Copy)]
pub enum StdBackend {
    /// R2 原生层:Rust 绑定表。
    Native(&'static ModuleSpec),
    /// R1 语言层:嵌入的纯 wlwl 源码,由 eval 侧解析、求值并缓存模块值。
    Lang(&'static StdSource),
}

impl StdBackend {
    pub fn path(&self) -> &'static str {
        match self {
            StdBackend::Native(spec) => spec.path,
            StdBackend::Lang(src) => src.path,
        }
    }

    /// 导出绑定表。语言层模块的成员由 `.wll` 源码声明、eval 侧在加载
    /// 时绑定,这里返回空切片;名册经 [`lang_exports`] 提取(镜像生成
    /// 器与锁测试的对账口径)。
    pub fn functions(&self) -> &'static [(&'static str, StdFn)] {
        match self {
            StdBackend::Native(spec) => spec.functions,
            StdBackend::Lang(_) => &[],
        }
    }
}

/// R1 源码模块登记表(单一清单的语言层半边)。新模块:在此登记 +
/// 更新 crate 目录注释 + 通过守门测试。
pub static LANG_SOURCES: &[StdSource] = &[
    StdSource {
        path: "wlwl:std.collection",
        source: include_str!("../wl/std/collection.wll"),
        // 混合模块:诊断发射器 + 值种类措辞 + 十个已归 R2 成员的实现
        // (`RANGE` 自 v0.11 M5;`MAP`/`FILTER`/`CHUNK`/`WINDOW` 自 v0.11.3
        // M5 L0-A-2;`ENUMERATE`/`ZIP`/`UNIQ`/`FLAT`/`JOIN` 自 L0-A-3a);
        // 其余 **17** 个成员的算法是纯 wlwl。
        kernels: &[
            ("_KIND", kernels::kernel_kind as StdFn),
            ("_DIAG_E0020", kernels::kernel_diag_e0020 as StdFn),
            ("_DIAG_E0022", kernels::kernel_diag_e0022 as StdFn),
            ("_DIAG_E0030", kernels::kernel_diag_e0030 as StdFn),
            // [D11-019] 原先这里还注入 `_DIAG_E0038`,M5 把 `RANGE` 沉回
            // R2 后门面不再有 `E0038` 发射点(唯一发射点是
            // `collection::kernel_range`)⇒ 死注入,已删。
            // [v0.11 M5] `RANGE` 单独沉回 R2 —— 基准实测 10 000 元素
            // 3.6 s、40 000 元素 86 s,每元素成本超线性(根因:wlwl 数组
            // 不可变,`PUSH` 每次复制整个数组),使语言规范 §6.6 的「100 万次
            // 简单循环 < 30 s」负载跑不完。门面只改名导出,导出面 / 签名 /
            // 语义 / 诊断一字未变 —— ADR-0021 §0.2:层归属变更不算破坏性变更。
            // 详见 `wl/std/collection.wll` 文件头与偏差 D11-012。
            ("_RANGE", collection::kernel_range as StdFn),
            // [v0.11.3 M5 / addendum-00 L0-A-2] 归层第一批:四档基准实测
            // 每元素成本随尺寸上涨(square 坐实,见 `benches/baseline.txt` L0 段),
            // 四者同归 L0-A 裁决。沿 `RANGE` 的同一形态:**kernel 注入 + 门面
            // 改名导出**,`EXPORT` 一字不动 ⇒ 成员面变化 0(§0 非目标)。
            // 形态依据与「为何不走 SPEC」的理由见 `collection.rs` 对应小节。
            ("_MAP", collection::kernel_map as StdFn),
            ("_FILTER", collection::kernel_filter as StdFn),
            ("_CHUNK", collection::kernel_chunk as StdFn),
            ("_WINDOW", collection::kernel_window as StdFn),
            // [v0.11.3 M5 / addendum-00 L0-A-3a] 归层第二批(纯累加器那一半)。
            // 形态同上一批。`SORT` / `SORT_BY` / `DEDUP_BY` / `GROUP_BY` /
            // `KEY_BY` **不在此列** —— 它们各带一个需要单独裁决的设计点
            // (排序稳定性与比较器调用次数、`DICT` 键控的物化形态),
            // 留在 L0-A-3b。见 `collection.rs` 对应小节。
            ("_ENUMERATE", collection::kernel_enumerate as StdFn),
            ("_ZIP", collection::kernel_zip as StdFn),
            ("_UNIQ", collection::kernel_uniq as StdFn),
            ("_FLAT", collection::kernel_flat as StdFn),
            ("_JOIN", collection::kernel_join as StdFn),
            // [v0.11.3 M5 / addendum-00 L0-A-3b] 归层第二批(下半):D 类三成员。
            // 键是 `STR(k)` 渲染串 ⇒ `HashMap<String, usize>` 是天然键,
            // **不需要给 `Value` 实现 `Hash`**;`Value::Dict` 的**键序**不动
            // (插入序 = 可观察序),内部索引 + 末次物化(ADR-0025 Q1)。
            // ⚠️ [ADR-0035] 字典的**表示**已改成 `Rc<DictInner>`(内部有键索引),
            // 但**键序仍是插入序** ⇒ 这条结论不变;本成员自己那张
            // `HashMap<String, usize>` 是**渲染串去重口径**,与字典的键索引是两件事。
            // ⚠️ `DEDUP_BY` 的去重口径是**渲染串**而非值相等,与 `UNIQ` 不同族。
            ("_GROUP_BY", collection::kernel_group_by as StdFn),
            ("_DEDUP_BY", collection::kernel_dedup_by as StdFn),
            ("_KEY_BY", collection::kernel_key_by as StdFn),
        ],
    },
    StdSource {
        path: "wlwl:std.str",
        source: include_str!("../wl/std/str.wll"),
        kernels: &[
            ("_KIND", kernels::kernel_kind as StdFn),
            ("_DIAG_E0022", kernels::kernel_diag_e0022 as StdFn),
            ("_DIAG_E0030", kernels::kernel_diag_e0030 as StdFn),
            // [v0.12.0 / S-1 甲案] `CAT` 归 **R2 原生内核** ⇒ 附录 A 的
            // 「层」列说它 R2,实现就得是 R2(否则快照陈述了一件假事)。
            // 形态与 `std.result` 的 `RESULT_ALL` / `TAKE_ERR` 同款:
            // **kernel 注入 + 门面直接改名导出**(门面是别名,不是包装闭包)。
            ("_CAT", kernels::kernel_cat as StdFn),
        ],
    },
    StdSource {
        path: "wlwl:std.math",
        source: include_str!("../wl/std/math.wll"),
        // 混合模块(规范 §7):门面在 wlwl 侧,浮点内核在这里;另加诊断
        // 发射器与种类措辞,好让诊断指名 `SQRT` / `POW` 而不是 kernel 名。
        // [v0.11.2 M4] 追加 15 条:超越函数族 + `TRUNC`(§7.1)。
        kernels: &[
            ("_KIND", kernels::kernel_kind as StdFn),
            ("_DIAG_E0030", kernels::kernel_diag_e0030 as StdFn),
            ("_SQRT", kernels::kernel_sqrt as StdFn),
            ("_POW", kernels::kernel_pow as StdFn),
            ("_LN", kernels::kernel_ln as StdFn),
            ("_LOG2", kernels::kernel_log2 as StdFn),
            ("_LOG10", kernels::kernel_log10 as StdFn),
            ("_EXP", kernels::kernel_exp as StdFn),
            ("_TRUNC", kernels::kernel_trunc as StdFn),
            ("_SIN", kernels::kernel_sin as StdFn),
            ("_COS", kernels::kernel_cos as StdFn),
            ("_TAN", kernels::kernel_tan as StdFn),
            ("_ASIN", kernels::kernel_asin as StdFn),
            ("_ACOS", kernels::kernel_acos as StdFn),
            ("_ATAN", kernels::kernel_atan as StdFn),
            ("_ATAN2", kernels::kernel_atan2 as StdFn),
            ("_SINH", kernels::kernel_sinh as StdFn),
            ("_COSH", kernels::kernel_cosh as StdFn),
            ("_TANH", kernels::kernel_tanh as StdFn),
            ("_POW_MOD", kernels::kernel_pow_mod as StdFn),
            // [v0.11.3 M7 / addendum-10 W-03] 任意精度十进制族(ADR-0031 D1)。
            // 每次运算都要构造一个新 `DICT`,与 D11-012 的数组平方级同族 ⇒ 归 R2。
            ("_DECIMAL", math_ext::decimal as StdFn),
            ("_DECIMAL_ADD", math_ext::decimal_add as StdFn),
            ("_DECIMAL_SUB", math_ext::decimal_sub as StdFn),
            ("_DECIMAL_MUL", math_ext::decimal_mul as StdFn),
            ("_DECIMAL_DIV", math_ext::decimal_div as StdFn),
            ("_DECIMAL_CMP", math_ext::decimal_cmp as StdFn),
            ("_DECIMAL_TO_STRING", math_ext::decimal_to_string as StdFn),
            ("_DECIMAL_ROUND", math_ext::decimal_round as StdFn),
            // [v0.11.3 M7 / addendum-10 W-04] 精确分数族(ADR-0031 D1 同款形状:
            // `{num: INTEGER, den: INTEGER}`,约分到最简、`den > 0`)。
            // ⚠ 分子分母是 **i64 而非任意精度**;溢出在**发生前**检查并报
            // `ERR([kind: OverflowError])`,不让语言层 `E0035`(会中止整个运行)
            // 冒进标准库成员里。
            ("_FRACTION", math_ext::fraction as StdFn),
            ("_FRACTION_ADD", math_ext::fraction_add as StdFn),
            ("_FRACTION_SUB", math_ext::fraction_sub as StdFn),
            ("_FRACTION_MUL", math_ext::fraction_mul as StdFn),
            ("_FRACTION_DIV", math_ext::fraction_div as StdFn),
            ("_FRACTION_CMP", math_ext::fraction_cmp as StdFn),
            ("_FRACTION_TO_STRING", math_ext::fraction_to_string as StdFn),
            (
                "_FRACTION_TO_DECIMAL",
                math_ext::fraction_to_decimal as StdFn,
            ),
            // [v0.11.3 M7 / addendum-10 W-06] 近似比较族(ADR-0031 D4)。
            // ⚠ `IS_INF` 补的是**缺口**:`==(x, x)` 对 ±inf 为 TRUE,自等判据
            // 抓不到它,而本库此前没有 `IS_INF` / `IS_NAN`。
            ("_APPROX_EQ", math_ext::approx_eq as StdFn),
            ("_IS_NAN", math_ext::is_nan as StdFn),
            ("_IS_INF", math_ext::is_inf as StdFn),
            ("_SIGNIFICANT_DIGITS", math_ext::significant_digits as StdFn),
            // [v0.11.3 M7 / addendum-10 W-05] 描述统计族(§7.5)。⚠ **不含 `MEAN`**
            // (ADR-0031 D2);混装沿用 `SUM` 的静默提升(ADR-0031 D3);
            // 空数组与「统计量无定义」一律 `NULL`(见 `stats.rs` 文件头)。
            ("_MEDIAN", stats::median as StdFn),
            ("_MODE", stats::mode as StdFn),
            ("_VARIANCE_S", stats::variance_s as StdFn),
            ("_VARIANCE_P", stats::variance_p as StdFn),
            ("_STDDEV_S", stats::stddev_s as StdFn),
            ("_STDDEV_P", stats::stddev_p as StdFn),
            ("_PERCENTILE", stats::percentile as StdFn),
            ("_CORRELATION", stats::correlation as StdFn),
            ("_LINEAR_FIT", stats::linear_fit as StdFn),
        ],
    },
    StdSource {
        path: "wlwl:std.test",
        source: include_str!("../wl/std/test.wll"),
        // 混合模块(规范 §8):断言载荷的构造在门面;注册表 / 计时 / 测试体
        // 调用在 R2。`EXPECT_ERR` **必须**在内核 —— 语言的 ERR 透明调用
        // 语义会在调用边界短路掉 ERR 实参,包一层 FUN 就拿不到 §8.3 要求的
        // `OK(x)`(`OK` 分支里装的是**整个 `ERR` 值**;X-31 / D-25)
        // (见 wl/std/test.wll 文件头与 test_native.rs 文档)。
        kernels: &[
            ("_KIND", kernels::kernel_kind as StdFn),
            ("_DIAG_E0022", kernels::kernel_diag_e0022 as StdFn),
            ("_DIAG_E0030", kernels::kernel_diag_e0030 as StdFn),
            ("_TEST", test_native::kernel_test as StdFn),
            ("_EXPECT_ERR", test_native::kernel_expect_err as StdFn),
            ("_RUN_TESTS", test_native::kernel_run_tests as StdFn),
            // [G-1 / v0.12.1] 需求清单 G-1 的四个新内核。
            // ⚠ 这四个**必须**是内核而不是门面(`EXPECT_ERR_CODE` 要接住**原生
            //   诊断**(ERR 透明调用会把它短路掉)、`SKIP` / `TEST_CASES` 的形状
            //   要与内核的识别口径同源、`TEMP_DIR` 要碰文件系统)⇒ 理由见
            //   `wl/std/test.wll` 文件头。
            (
                "_EXPECT_ERR_CODE",
                test_native::kernel_expect_err_code as StdFn,
            ),
            ("_SKIP", test_native::kernel_skip as StdFn),
            ("_TEST_CASES", test_native::kernel_test_cases as StdFn),
            ("_TEMP_DIR", test_native::kernel_temp_dir as StdFn),
        ],
    },
    StdSource {
        path: "wlwl:std.result",
        source: include_str!("../wl/std/result.wll"),
        // [v0.11.3 M7 / addendum-11 W-02] `OK` / `ERR` 组合子。
        // ⚠ **它现在是一个混合模块**(W-04 起不再是零 kernel):W-02 那三条
        // (`RESULT_MAP` / `AND_THEN` / `FLATTEN`)仍是**零 kernel** 的纯 R1 ——
        // `UNWRAP_OR(x, d)` 一个函数同时给出「剥 `OK` 外壳」与「拒绝非
        // RESULT`,所以它们不需要任何 R2 内核(见 `result.wll` 头部与
        // `ADR-0029` §1)。`NULL_OR` 也是纯 R1(只二选一,不建数组)。
        //
        // [v0.11.3 M7 / addendum-11 **W-04**] `RESULT_ALL` / `RESULT_ANY`
        // 归 R2:两者都要把 n 个载荷收集成新数组,而 R1 的累加链
        // `SET(acc, +(acc, [v]))` 每次复制整个数组 —— 实测 n 每翻一倍耗时
        // 约 ×3(n=4000 时 765 ms),标准库不该带这条曲线。与 `std.collection`
        // 归层那十个成员同款理由,同款形态:kernel 注入 + 门面改名导出。
        //
        // ⚠ **它没有 `SPEC`** —— 与 `std.collection` / `std.math` / `std.test`
        // 同款。⚠ 且它**不复刻** `IS_OK` / `IS_ERR` / `UNWRAP_OR` / `UNWRAP`
        // 四个全局内建(`ADR-0029` §4b)。
        kernels: &[
            ("_RESULT_ALL", result::kernel_result_all as StdFn),
            ("_RESULT_ANY", result::kernel_result_any as StdFn),
            // [项目扩展 / G-23] `TAKE_ERR` —— **一步式「检查并消费」**。
            //
            // ⚠ **必须在内核**：§8.2 的墙是「实参为 `ERR` ⇒ 不求函数体」，
            //   判据是**被调用者的名字**在不在消费者注册表里 ⇒ R1 门面（闭包）
            //   **拿不到**那个 `ERR` ⇒ 门面版本永远拿不到载荷。
            //   与 `EXPECT_ERR` 同款形状（见 `wl/std/result.wll` 与
            //   `wl/std/test.wll` 的文件头）。
            ("_TAKE_ERR", result::kernel_take_err as StdFn),
        ],
    },
    // [v0.12.1 / W-16] `std.http` —— HTTP 请求解析 + 响应构造（需求清单 C-1 / C-2）。
    //
    // ⚠ **纯逻辑 ⇒ R1**（`ADR-0021` 分层）：请求行/头块/体切分全是字符串与字节
    //   的处理，不触系统调用 ⇒ 用纯 wlwl 写；原生层只借两个**共享**内核。
    //
    // ⚠ `EXPORT` 必须写在**一行**里 —— `lang_exports` 是**逐行**扫的
    //   （拆成多行 ⇒ 附录 A 镜像生成器会扫出**零个成员**）。
    StdSource {
        path: "wlwl:std.http",
        source: include_str!("../wl/std/http.wll"),
        // 元数错由解释器自己报 ⇒ 不需要 `_DIAG_E0022`。
        kernels: &[
            ("_KIND", kernels::kernel_kind as StdFn),
            ("_DIAG_E0030", kernels::kernel_diag_e0030 as StdFn),
            // [W-17 / C-3 / C-8 / C-9] `SERVE_STREAM` 的**私有 R2 内核**
            // （Keep-Alive 循环 + 分级请求预算 + 头/体上限 431/413）。
            // ⚠ 它**不是** `std.net` 的公共面成员 —— 公共名只有
            //   `std.http::SERVE_STREAM` 一个 ⇒ 规范侧只需登记那一个
            //   （§6.2 的新成员表里 `std.net` **没有**这一条）。
            ("_SERVE_STREAM", net::tcp_serve_stream as StdFn),
            // [W-20 / C-11 / A-2] 客户端出站的三个**私有 R2 内核**
            // （`GET` / `POST` / `REQUEST`）：**客户端**能解 chunked 响应、
            // `https://` 走 `tls:CONNECT`。⇒ 公共面只 +3 个 `std.http` 成员，
            // `std.net` **不增**（`net::SPEC` 一个字节未动）。
            ("_HTTP_GET", net::http_client_get as StdFn),
            ("_HTTP_POST", net::http_client_post as StdFn),
            ("_HTTP_REQUEST", net::http_client_request as StdFn),
            // [T-05 / 审计 §5.3 ⑭] `STATIC_FILE` 的**符号链接逃逸闸** ——
            // **真解析**符号链接后的包含判定（`PATH_CONTAINS` 是词法判定 ⇒
            // 根内一个指向根外的链接仍判合法 ⇒ 会把根外文件端出去）。
            // ⚠ 它是**私有内核** ⇒ **不进公共面** ⇒ 规范侧**零改动**
            //   （加公共成员要动 v1.0.4 + 附录 A ⇒ 本轮不做）。
            ("_RESOLVE_UNDER", fs::resolve_under as StdFn),
        ],
    },
];

/// From an R1 source file, extract the exported names: the string literals
/// inside an `EXPORT([...])` declaration.
///
/// This is the reconciliation surface for the appendix-A mirror generator and
/// the tests; **runtime loading does not go through it** — eval extracts
/// exports from the AST via `collect_exports` (the authoritative path), and the
/// `stdlib_appendix_a_sync` lock test catches the two sides disagreeing.
///
/// [D11-019] Trailing comments are truncated before the `[`/`]` are located.
/// Previously the slice ran to the **last** `]` on the line, so a comment
/// containing both a bracket and a quote leaked phantom exports
/// (`EXPORT(["A"]); // see "B" in [notes]` parsed as `A`, `B`). The review's
/// example (`// don't touch "C"`, no bracket) happened *not* to trigger — the
/// bracket is what widens the slice.
///
/// This is a scanner over a controlled format, so it is deliberately dumb: it
/// understands one declaration per line, double-quoted names, and nothing else.
/// `wlwl-eval` keeps a cross-check test asserting
/// `lang_exports(src) == collect_exports(parse(src))` for every shipped R1
/// module, because this function and the appendix-A mirror share one source —
/// a scanner bug would otherwise be self-consistently green.
pub fn lang_exports(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in source.lines() {
        // Truncate at the first `;` or `//` — the declaration ends there, and
        // anything past it is prose that may contain brackets and quotes.
        let t = line.trim();
        let t = match t.find(";") {
            Some(i) => &t[..i],
            None => t,
        };
        let t = match t.find("//") {
            Some(i) => &t[..i],
            None => t,
        };
        let t = t.trim();
        let Some(rest) = t.strip_prefix("EXPORT(") else {
            continue;
        };
        let (Some(a), Some(b)) = (rest.find('['), rest.rfind(']')) else {
            continue;
        };
        for name in rest[a + 1..b].split('"').skip(1).step_by(2) {
            if !name.is_empty() {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// Resolve a `wlwl:std.X` path to its implementation backend. Returns
/// `None` for anything that doesn't match — the eval side will then
/// surface `E0040 module 'X' not found` (treating the namespace path
/// as a module name).
pub fn resolve(path: &str) -> Option<StdBackend> {
    if let Some(src) = LANG_SOURCES.iter().find(|s| s.path == path) {
        return Some(StdBackend::Lang(src));
    }
    let spec = match path {
        "wlwl:std.io" => &io::SPEC,
        "wlwl:std.fs" => &fs::SPEC,
        "wlwl:std.json" => &json::SPEC,
        // [v0.11.3 M8 / addendum-14 / ADR-0034] `std.ai` / `std.agent` **已移出**
        // `wlwl:std.*`,改用非 `std` 前缀 —— 见下面 `OFFICIAL_PKG_SPECS`。
        // ⚠ `resolve("wlwl:std.ai")` 现在返回 **`None`** 而不是空 `SPEC`:
        //   空壳会让 `resolve()` 仍返回它,而那正是「假搬」—— 见
        //   `addendum-14` §4 给出的分界判据。
        "wlwl:std.format" => &format::SPEC,
        "wlwl:std.encode" => &encode::SPEC,
        "wlwl:std.text" => &text::SPEC,
        "wlwl:std.sanitize" => &sanitize::SPEC,
        // [v0.11.3 M6 / addendum-01 A1] 时间能力第一片:两个纯读成员。
        "wlwl:std.time" => &time::SPEC,
        // [v0.11.3 M6 / addendum-07] Zstandard + DEFLATE 家族。
        "wlwl:std.compress" => &compress::SPEC,
        // [v0.11.3 M6 / addendum-06] 文件系统扩充 + 进程 / 环境。
        "wlwl:std.env" => &env::SPEC,
        "wlwl:std.process" => &process::SPEC,
        // [v0.11.3 M6 / addendum-08] 显式播种的 RNG。
        "wlwl:std.rand" => &rand::SPEC,
        // [v0.11.3 M6 / addendum-02] 正则。
        "wlwl:std.regex" => &regex::SPEC,
        // [v0.11.3 M6 / addendum-05 W-02] 网络的第一刀是**两个纯函数**
        // (`URL_PARSE` / `URL_JOIN`);`HTTP_*` 属 W-03,形态由 `ADR-0028`
        // (Accepted, D1 **带条件冻结**) 定死。
        "wlwl:std.net" => &net::SPEC,
        // [v0.12.1 / W-26] `std.log` 结构化日志 + 运行时指标（需求清单 F-1 / F-2）。
        "wlwl:std.log" => &log::SPEC,
        // [v0.12.1 / W-13] `std.sync` 原子共享容器（需求清单 B-4 的候选 (a)）。
        "wlwl:std.sync" => &sync::SPEC,
        // [v0.12.1 / W-15] `std.signal` OS 信号 + 优雅停机（需求清单 B-7）。
        "wlwl:std.signal" => &signal::SPEC,
        // [v0.11.3 M8 / addendum-14 / ADR-0034 D2] 两个**官方包**的成员路径。
        //
        // ⚠ 为什么它们仍由这张表解析、而不是由 `wlwl.toml` 的 `[namespaces]`:
        //   清单机制**只**产出磁盘上的 R1 `.wll` 模块(`resolve_namespace` 无条件
        //   构造 `<dir>/<name>.wll`),**没有任何路径能让它到达原生 `SPEC`**;
        //   而 `ai` / `agent` 是 **R2 原生**(真 HTTP 走 `reqwest`)。
        //   ⇒ 这是 ADR-0034 D1 撤回时记录的那条缺口。**形态上的差距**:
        //   包**仍以 `wlwl-std` 的 `real-ai` feature 编译**,没有独立的 crate
        //   边界,也没有独立的分发产物 ⇒ 按 `addendum-14` §6 如实记为**部分完成**。
        //
        // ⚠ 前缀**不能**是 `wlwl:`:`parse_ns_path` 对 `wlwl:` 开头直接返回 `None`
        //   (那是 std 的保留前缀),实测 `IMPORT("wlwl:ai", …)` ⇒ `E0040`,且它把
        //   整个路径当文件名去找。见 ADR-0034 D2 的硬约束。
        // 包名本身也可解析(不只是 `ai:ask` 那些成员路径):
        // 附录 A 镜像的模型是「一命名空间一路径」,而
        // `namespace_paths()` 也是从 `ModuleSpec.path` 枚举的 —— 只让 `ai:ask` 能解析、
        // 而不让 `ai` 能解析的话,镜像会拿到一个**没有对应行**的实现真相。
        "ai" => &ai::SPEC,
        "agent" => &agent::SPEC,
        "ai:ask" => &ai::SPEC,
        "ai:embed" => &ai::SPEC,
        "ai:complete" => &ai::SPEC,
        "ai:ask_stream" => &ai::SPEC,
        "ai:ask_all" => &ai::SPEC,
        "agent:task" => &agent::SPEC,
        "agent:tool" => &agent::SPEC,
        "agent:call_tool" => &agent::SPEC,
        "agent:model" => &agent::SPEC,
        "agent:context" => &agent::SPEC,
        _ => return None,
    };
    Some(StdBackend::Native(spec))
}

// ── 诊断助手(边界直通后错误直接构造为 WlwlError,定位取入口文件)──

/// 值的种类名(诊断措辞用)。
pub fn value_kind(v: &Value) -> &'static str {
    type_name(v)
}

/// 调用任意可调用值(闭包 / `NativeFn`),**原样回传 `Outcome`**。
///
/// 挂起(`Signal::Yield`)不在这里消费 —— `wlwl_value::StdFn` 的契约
/// (结构化并发,spec §17)要求 std 层把回调的挂起信号原样穿透,交回调度器。
///
/// [D11-019] 此前本函数只取 `Outcome::value`,信号被就地丢弃,而它当时
/// 唯一的消费者是 `std.test` 的 `RUN_TESTS`。后果不是「少传一个信号」
/// 而是一条**假通过**:测试体里一旦出现 `YIELD()`,回调在该点被截断,
/// `RUN_TESTS` 拿到的是挂起点的值(`NULL`),按 §8「非 `ERR` 即通过」
/// 记成 `passed = TRUE` —— 体里后面的断言一次都没跑。实测(release 包):
/// `TEST("t", FUN(() → YIELD(); ASSERT(FALSE)))` 判为通过。
/// 调用方现在必须显式处理 `Outcome.signal`。
///
/// 同处 `collection.rs` 的 `arity` / `type_err` / `not_callable` /
/// `short_circuit_err` **没有**上移:R1 门面把元数/类型/回调检查改由注入
/// kernel 发射(见 [`kernels`]),这些助手随 R2 实现一起消失,搬上来就是死代码。
pub(crate) fn call_callable(
    host: &mut dyn StdHost,
    fn_name: &str,
    callable: &Value,
    args: Vec<Value>,
) -> WlwlResult<Outcome> {
    host.call(callable, args, fn_name)
}

/// 每个 R2 std 模块的 `SPEC` —— **实现真相**。
///
/// [v0.11.3 M6 / addendum-05 收口] 这份清单此前只活在 `mod tests` 里,而
/// 附录 A 镜像的登记表(`wlwl_eval::stdlib_mirror::NAMESPACE_META`)是**另抄
/// 一份**的。实测那次两边**漏了同样四个命名空间**(`std.rand` / `std.env` /
/// `std.process` / `std.compress`)——`stdlib_appendix_a_sync` 照样全绿,
/// 因为它对账的两侧读的是同一份登记表。⇒ 两侧同源的守卫**防不住「登记表
/// 本身漏了」**,必须有一道拿**实现真相**去夹逼登记表的独立守卫。
/// 那道守卫在 `wlwl-eval` 的
/// `stdlib_mirror::tests::layer_meta_covers_exactly_the_resolvable_namespaces`,
/// 靠的就是本清单经 [`namespace_paths`] 暴露出去。
///
/// ⚠ 本行原先写的是 `namespace_meta_covers_every_resolvable_namespace` ——
///
/// **仓里没有这个名字的测试**。守卫本身**在**(名字是上面那个),只是指针过期。
/// ⚠ 而「指针解析不到」**不等于**「被指的东西不存在」:我当时正是从这个
///   名字对不上直接推出「那道守卫根本没写、附录 A 漂移因此无人发现」——**错的**。
///   守卫一直在,做的正是注释描述的双向对账。附录 A 那次漂移,按
///   `stdlib_mirror.rs` 自述,发生在**修复前**(当时反向那半边写的是一份写死的
///   10 条路径清单、没跟着实现走);那个修复早已在仓里。
///   ⇒ 本次改的是**指针**,守卫**一行未动**。
pub static NATIVE_SPECS: &[&ModuleSpec] = &[
    &io::SPEC,
    &fs::SPEC,
    &json::SPEC,
    &ai::SPEC,
    &agent::SPEC,
    &format::SPEC,
    &encode::SPEC,
    &text::SPEC,
    &sanitize::SPEC,
    // [v0.11.3 M6 / addendum-01 A1] 时间能力第一片(两个纯读成员)。
    &time::SPEC,
    // [v0.11.3 M6 / addendum-08] 显式播种的 RNG(四个成员)。
    &rand::SPEC,
    // [v0.11.3 M6 / addendum-07] 压缩(八个成员)。
    &compress::SPEC,
    // [v0.11.3 M6 / addendum-06] 进程环境(4 成员)与子进程(2 成员)。
    &env::SPEC,
    &process::SPEC,
    // [v0.11.3 M6 / addendum-02] 正则(RE2 式线性时间)。
    &regex::SPEC,
    // [v0.11.3 M6 / addendum-05 W-02..W-04] 网络:`URL_PARSE` / `URL_JOIN`
    // 两个纯函数 + `HTTP_GET` / `HTTP_POST` / `HTTP_REQUEST`(形态由
    // `ADR-0028` 定死,D1 **带条件冻结**)。
    &net::SPEC,
    &log::SPEC,
    // [v0.12.1 / W-13] `std.sync` 原子共享容器（八个成员）—— 需求清单 B-4 的候选 (a)。
    &sync::SPEC,
    // [v0.12.1 / W-15] `std.signal` OS 信号 + 优雅停机（两个成员）——
    // 需求清单 B-7：`ON_SIGNAL` / `STOP`。
    &signal::SPEC,
];

/// 全部可 [`resolve`] 的命名空间路径(R1 门面 + R2 原生),**实现真相**。
///
/// 这是附录 A 镜像登记表应当覆盖的那一份清单。
pub fn namespace_paths() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = LANG_SOURCES.iter().map(|s| s.path).collect();
    v.extend(NATIVE_SPECS.iter().map(|s| s.path));
    v
}

// ── 直通边界包装(内部表示模块共用,ADR-0022 §4)──

/// 把「serde_json 内部表示」的旧式函数包成直通 StdFn:
/// Value →(values_to_json)→ 内部表示 →(f)→ json_to_value → Value。
/// 转换失败(闭包/NaN/整数键等不可表示)与旧边界一致地报 E0030。
///
/// [D11-019] 原先还有一个 `_name: &str` 形参,18 个调用点全都传了函数名
/// 而**没有任何一处读它** —— 诊断消息的措辞来自内层函数自己(`wrap` 无法
/// 把名字塞进 serde_json 侧的消息)。已删,免得下一个人以为它有用。
pub(crate) fn wrap(
    host: &mut dyn StdHost,
    f: fn(&mut StdCtx, Vec<serde_json::Value>) -> Result<serde_json::Value, compat::StdError>,
    args: Vec<Value>,
) -> Result<Outcome, WlwlError> {
    let jargs = match crate::json::values_to_json(&args) {
        Ok(v) => v,
        Err((code, msg)) => return Err(host.ctx().err(code, msg)),
    };
    match f(host.ctx(), jargs) {
        Ok(v) => Ok(Outcome::normal(crate::json::json_to_value(v))),
        Err(e) => Err(host.ctx().err(e.code, e.message)),
    }
}

#[cfg(test)]
mod tests {
    /// [v0.11.3 M8 / addendum-14 §4 / ADR-0034] **「真搬」与「假搬」的分界断言。**
    ///
    /// `addendum-14` §4 原文:「`resolve("wlwl:std.ai")` ⇒ **`None`**(不是空 `SPEC`)|
    /// **这条是「真搬」与「只 feature 掉」的分界**」。
    ///
    /// ⚠ 为什么「不是空 SPEC」是重点:留一个**空壳 SPEC** 会让 `resolve()` 仍返回
    ///   `Some(...)`,于是 `IMPORT("wlwl:std.ai", …)` 在**名字解析上**照样成功,
    ///   降级就成了纯文档动作 —— 那才是「假搬」。所以这条断的是
    ///   **`None` 而不是「成员数为 0」**。
    ///
    /// ⚠ 另一半同样重要:新路径**必须可达**。只断旧路径为 `None` 的话,
    ///   「把两个命名空间删掉」也能让测试变绿 —— 那不是降级,是砍功能
    ///   (`addendum-14` §0 的非目标之一)。
    #[test]
    fn std_ai_and_agent_are_demoted_to_official_packages() {
        // ① 旧路径**不存在**,且不是空壳。
        for gone in ["wlwl:std.ai", "wlwl:std.agent"] {
            assert!(
                resolve(gone).is_none(),
                "{gone} must not resolve; an empty SPEC would still resolve and count as a fake demotion"
            );
        }
        // ② 新路径**可达**,且成员面一字未少(5 + 5)。
        for (path, want) in [
            ("ai:ask", 5usize),
            ("ai:embed", 5),
            ("ai:complete", 5),
            ("ai:ask_stream", 5),
            ("ai:ask_all", 5),
            ("agent:task", 5),
            ("agent:tool", 5),
            ("agent:call_tool", 5),
            ("agent:model", 5),
            ("agent:context", 5),
        ] {
            let got = resolve(path).expect("the official package path must resolve");
            let n = match got {
                StdBackend::Native(s) => s.functions.len(),
                StdBackend::Lang(_) => panic!("{path} must be R2 native, not an R1 source module"),
            };
            assert_eq!(n, want, "{path} member count changed");
        }
        // ③ ⚠ 前缀**不能**是 `wlwl:`:`parse_ns_path` 对 `wlwl:` 开头直接返回
        //    `None`(std 的保留前缀)。这条钉住它,免得日后有人把名字改回去 ——
        //    实测 `IMPORT("wlwl:ai", …)` 会落进「裸模块名」分支被当成文件名。
        for forbidden in ["wlwl:ai", "wlwl:agent", "wlwl:pkg.ai"] {
            assert!(
                resolve(forbidden).is_none(),
                "{forbidden} must not resolve: `wlwl:` is the reserved std prefix"
            );
        }
    }

    use super::*;

    #[test]
    fn std_ctx_default_is_empty() {
        let ctx = StdCtx::default();
        assert!(ctx.argv.is_empty());
        assert!(ctx.env.is_empty());
        assert!(ctx.tests.is_empty());
    }

    #[test]
    fn std_ctx_from_process_sees_argv() {
        let ctx = StdCtx::from_process();
        assert!(!ctx.argv.is_empty());
    }

    // ---- resolve ----

    #[test]
    fn resolve_io() {
        let s = resolve("wlwl:std.io").expect("io resolves");
        assert_eq!(s.path(), "wlwl:std.io");
    }
    #[test]
    fn resolve_fs() {
        let s = resolve("wlwl:std.fs").expect("fs resolves");
        assert_eq!(s.path(), "wlwl:std.fs");
    }
    #[test]
    fn resolve_json() {
        let s = resolve("wlwl:std.json").expect("json resolves");
        assert_eq!(s.path(), "wlwl:std.json");
    }
    #[test]
    fn resolve_ai() {
        // [v0.11.3 M8 / ADR-0034 D2] 成员路径是 `ai:ask` 那一组;包名 `ai` 也可解析
        // (附录 A 镜像按「一命名空间一路径」模型取路径)。
        let s = resolve("ai:ask").expect("ai:ask resolves");
        assert_eq!(s.path(), "ai");
        assert_eq!(resolve("ai").expect("ai resolves").path(), "ai");
    }
    #[test]
    fn resolve_agent() {
        let s = resolve("agent:task").expect("agent:task resolves");
        assert_eq!(s.path(), "agent");
        assert_eq!(resolve("agent").expect("agent resolves").path(), "agent");
        let names: Vec<&str> = s.functions().iter().map(|(n, _)| *n).collect();
        assert_eq!(names, vec!["TASK", "TOOL", "CALL_TOOL", "MODEL", "CONTEXT"]);
    }

    #[test]
    fn resolve_format() {
        let s = resolve("wlwl:std.format").expect("format resolves");
        assert_eq!(s.path(), "wlwl:std.format");
        let names: Vec<&str> = s.functions().iter().map(|(n, _)| *n).collect();
        assert_eq!(names, vec!["FORMAT", "FORMAT_NAMED"]);
    }
    #[test]
    fn resolve_collection() {
        // [v0.11 M3-1] collection 以纯 wlwl 重写为终态(ADR-0021 判定准则
        // 3:非敏感库默认归宿 R1)。R2 原生实现已删,成员面改由嵌入源码的
        // `EXPORT` 声明;成员**内容**的对拍由
        // `wlwl-eval/tests/collection_contract.rs` 对标准库规范 §5 逐条做,
        // 这里只锁「解析到 Lang 后端 + 成员数」。
        //
        // [v0.11.2 M3] 17 → 27:M3 追加的十个成员同为 R1(成本理由见
        // stdlib §5 —— 建数组的成员在语言层是平方级,把它们沉 R2 能让这
        // 十个快,但 `MAP` / `FILTER` / `UNIQ` 等仍慢,那是治标)。
        let s = resolve("wlwl:std.collection").expect("collection resolves");
        let StdBackend::Lang(src) = s else {
            panic!("collection must be R1 now, got a native backend")
        };
        let names = lang_exports(src.source);
        assert_eq!(names.len(), 27, "collection member set: {names:?}");
    }
    #[test]
    fn resolve_test() {
        // [v0.11 M3-3] 混合形态:门面在 wlwl 侧(R1),注册表 / 计时 / 测试体
        // 调用在 R2 内核(见 test_native.rs)。6 条成员面的**内容**对拍由
        // `wlwl-eval/tests/test_contract.rs` 对标准库规范 §8 逐条做,这里只
        // 锁「解析到 Lang 后端 + 成员数」。
        let s = resolve("wlwl:std.test").expect("test resolves");
        let StdBackend::Lang(src) = s else {
            panic!("std.test must be R1 (facade) now, got a native backend")
        };
        let names = lang_exports(src.source);
        assert_eq!(names.len(), 13, "std.test member set: {names:?}");
    }
    #[test]
    fn resolve_unknown_returns_none() {
        assert!(resolve("wlwl:std.unknown").is_none());
        assert!(resolve("wlwl:std.ioo").is_none());
        assert!(resolve("").is_none());
        assert!(resolve("std.io").is_none()); // missing namespace
    }

    // ---- lang_exports ----

    #[test]
    fn lang_exports_scan_handles_multi_member_lines() {
        let md = lang_exports("LET(A, 1);\nEXPORT([\"A\", \"B_2\"]);\n");
        assert_eq!(md, vec!["A".to_string(), "B_2".to_string()]);
        assert!(lang_exports("LET(A, 1);\n").is_empty());
    }

    // [D11-019] 行尾注释里的括号 + 引号会撑大扫描区间,产出幻影导出。
    // 触发条件是**括号**(`rfind(']')` 取的是行内最后一个 `]`),引号单独
    // 不触发 —— 审查报告给的例子(`// don't touch "C"`)实测不触发,这里
    // 两个形态都钉住,免得「修好了」只是换了个触发条件。
    #[test]
    fn lang_exports_ignores_quotes_in_a_trailing_comment() {
        assert_eq!(
            lang_exports("EXPORT([\"A\"]); // don't touch \"C\""),
            vec!["A"]
        );
    }

    #[test]
    fn lang_exports_ignores_brackets_and_quotes_in_a_trailing_comment() {
        assert_eq!(
            lang_exports("EXPORT([\"A\"]); // see \"B\" in [notes]"),
            vec!["A"]
        );
        assert_eq!(
            lang_exports("EXPORT([\"A\", \"B\"]); /* keep \"NAMES\" order */"),
            vec!["A", "B"]
        );
        // 注释里有 `]` 但没引号:同样不得改变结果。
        assert_eq!(lang_exports("EXPORT([\"A\"]); // see [D11-012]"), vec!["A"]);
    }

    // ---- 文档与命名约定的守门测试(C5′)----

    /// 每个 std 模块的 `SPEC`。R2 侧引用 SPEC 本体。
    /// 每个 std 模块的 `SPEC`(模块级 `NATIVE_SPECS`,见那里的说明)。
    use super::NATIVE_SPECS as ALL_SPECS;

    #[test]
    fn every_module_is_listed_in_the_crate_catalog() {
        let catalog = include_str!("lib.rs");
        for spec in ALL_SPECS {
            assert!(
                catalog.contains(spec.path),
                "`{}` is a std module but missing from the crate-level \
                 module catalog in lib.rs",
                spec.path
            );
        }
        for src in LANG_SOURCES {
            assert!(
                catalog.contains(src.path),
                "`{}` is an R1 std module but missing from the crate-level \
                 module catalog in lib.rs",
                src.path
            );
        }
    }

    /// R1 语言层守门:resolve 命中 Lang 后端、导出 UPPER_SNAKE 且有 LET 绑定。
    #[test]
    fn lang_sources_resolve_and_export_upper_snake() {
        for src in LANG_SOURCES {
            match resolve(src.path) {
                Some(StdBackend::Lang(s)) => assert_eq!(s.path, src.path),
                other => panic!(
                    "{} must resolve to the Lang backend, got {:?}",
                    src.path,
                    other.map(|b| b.path())
                ),
            }
            let exports = lang_exports(src.source);
            assert!(
                !exports.is_empty(),
                "{} must declare EXPORT members",
                src.path
            );
            let mut seen = std::collections::HashSet::new();
            for name in &exports {
                assert!(
                    name.chars()
                        .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit()),
                    "{} exports `{name}`, which is not UPPER_SNAKE",
                    src.path
                );
                assert!(
                    seen.insert(name.as_str()),
                    "{} exports `{name}` twice",
                    src.path
                );
                assert!(
                    src.source.contains(&format!("LET({name},")),
                    "{} exports `{name}` but no `LET({name}, ...)` binding exists",
                    src.path
                );
            }
        }
    }

    /// 命名约定(C5′):`SPEC.path` 与 `resolve()` 的键一致,导出名
    /// 全是 UPPER_SNAKE,且没有重复。
    #[test]
    fn module_paths_and_export_names_follow_the_naming_convention() {
        for spec in ALL_SPECS {
            let resolved = resolve(spec.path)
                .unwrap_or_else(|| panic!("{} must resolve to a SPEC", spec.path));
            assert_eq!(
                resolved.path(),
                spec.path,
                "SPEC.path must match its resolve() key"
            );
            let mut seen = std::collections::HashSet::new();
            for (name, _) in spec.functions {
                assert!(
                    name.chars()
                        .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit()),
                    "{} exports `{name}`, which is not UPPER_SNAKE",
                    spec.path
                );
                assert!(!name.is_empty(), "{} exports an empty name", spec.path);
                assert!(seen.insert(*name), "{} exports `{name}` twice", spec.path);
            }
        }
    }

    /// `src/` 下每个**命名空间**文件都必须在自己的文档头里写清自己的路径,
    /// 且**必须已登记进 `ALL_SPECS`**。
    ///
    /// 豁免名单(`NOT_A_NAMESPACE`)是三个**不是命名空间**的内部文件:
    /// `compat.rs` 是 serde_json 内部表示的兼容层;`kernels.rs` 是注入 R1
    /// 门面的**模块无关**内核表(M3-0);`test_native.rs` 是 `std.test` 的
    /// **R2 内核** —— M3-3 起该模块的对外契约层是 R1 门面 `wl/std/test.wll`,
    /// 这个文件只提供内核实现,不再持有成员名册(见其文件头)。三者都不该有
    /// `SPEC`;给它们硬造一个反而会让 `resolve()` 认得一个规范里不存在的
    /// 命名空间。豁免是**显式列举**的:新增文件默认要被这条守卫拦住。
    #[test]
    fn every_module_file_documents_and_registers_its_own_path() {
        const NOT_A_NAMESPACE: &[&str] = &[
            "lib.rs",
            "compat.rs",
            "kernels.rs",
            "test_native.rs",
            // [v0.11 M5] std.collection 的 R2 内核(M5 裁决:`RANGE` 单独
            // 沉回 R2;v0.11.3 M5 L0-A-2 再加 `MAP`/`FILTER`/`CHUNK`/`WINDOW`,
            // L0-A-3a 再加 `ENUMERATE`/`ZIP`/`UNIQ`/`FLAT`/`JOIN`,
            // 余 17 成员仍 R1)。同 test_native.rs:内核代码跟它
            // 服务的模块放一起,故不持 SPEC。
            "collection.rs",
            // [v0.11.3 M6 / addendum-03] Unicode 规范化内核:生成表
            // (`unicode/norm.rs`)+ 手写算法 (`unicode/canon.rs`)。`NFC` /
            // `NFD` / `NFC_QC` 三个成员是 `std.text` 的,本模块不持 SPEC,
            // 只被它们转发调用。
            "unicode.rs",
            // [v0.11.3 M7 / addendum-11 W-04] `std.result` 的 R2 内核。
            // 同 `collection.rs`:内核代码跟它服务的模块放一起,故本模块不持
            // `SPEC` —— 成员名册由 `wl/std/result.wll` 的 `EXPORT` 决定
            // (`RESULT_ALL` / `RESULT_ANY` 走 kernel 注入 + 门面改名导出,
            // `EXPORT` 里仍是用户可见的名字)。W-02 那三条与 `NULL_OR` 是纯
            // R1,不需要任何内核。
            "result.rs",
            // [v0.11.3 M7 / addendum-10 W-03] `std.math` 的任意精度十进制内核
            // (`DECIMAL` 族, ADR-0031 D1)。同 `collection.rs`:`std.math` 的
            // 成员名册由 `wl/std/math.wll` 的 `EXPORT` 决定,本文件只提供内核
            // 实现(kernel 注入 + 门面改名导出,`EXPORT` 里是用户可见的名字)。
            // ⚠ 本文件**不含** `MEAN` —— `SUM` + `/` 已覆盖(ADR-0031 D2)。
            "math_ext.rs",
            // [v0.11.3 M7 / addendum-10 W-05] `std.math` 的描述统计内核
            // (`MEDIAN` / `MODE` / 方差·标准差的样本/总体两套 / `PERCENTILE` /
            // `CORRELATION` / `LINEAR_FIT`)。同 `collection.rs`:成员名册由
            // `wl/std/math.wll` 的 `EXPORT` 决定,本文件只提供内核实现。
            // ⚠ **不含 `MEAN`** —— `SUM` 加 `/` 已覆盖(`ADR-0031` D2)。
            "stats.rs",
            // [项目扩展 / G-01] 传输层内核（`TCP_LISTEN` / `TCP_ACCEPT` / `TCP_RECV` /
            // `TCP_SEND` / `TCP_PEER` / `TCP_LOCAL_ADDR` / `TCP_SET_TIMEOUT` /
            // `TCP_CLOSE` / `TCP_CLOSE_LISTENER`）。同 `collection.rs` / `stats.rs`:
            // **成员名册由 `wlwl:std.net` 的 `SPEC` 决定**（见 `net.rs`），本文件只提供
            // 内核实现 ⇒ 不持 `SPEC`。
            //
            // ⚠ 为什么挂 `wlwl:std.net` 而不是新开一个命名空间：那会让附录 A 的
            //   差异从「`std.net` 多 9 个成员」变成「多一整个命名空间」—— 后者要动
            //   `namespace_paths()` / `NATIVE_SPECS` / `NAMESPACE_META` 三处，
            //   且让「公共面多了一个命名空间」这件事更难解释。
            "tcp.rs",
        ];
        let mut files: Vec<String> = std::fs::read_dir("src")
            .expect("unit tests run with the package root as cwd")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".rs") && !NOT_A_NAMESPACE.contains(&n.as_str()))
            .collect();
        files.sort();
        assert_eq!(
            files.len(),
            ALL_SPECS.len(),
            "src/ has {} namespace file(s) but ALL_SPECS registers {}; \
             a new src/*.rs must either register a SPEC here or be added to \
             NOT_A_NAMESPACE with a reason",
            files.len(),
            ALL_SPECS.len()
        );
        for name in &files {
            let source =
                std::fs::read_to_string(format!("src/{name}")).expect("module source readable");
            let spec = ALL_SPECS
                .iter()
                .find(|s| source.contains(&format!("path: \"{}\"", s.path)))
                .unwrap_or_else(|| {
                    panic!("{name}: no registered SPEC.path matches — add its SPEC to ALL_SPECS")
                });
            assert!(
                source.contains(spec.path),
                "{name} must name its own module path `{}` in its doc header",
                spec.path
            );
        }
    }
}
