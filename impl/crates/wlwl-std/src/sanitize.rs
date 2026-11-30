//! [v0.11.3 M1] `wlwl:std.sanitize` — 输出安全(R2,旗舰特色功能)。
//!
//! ## 威胁模型(规范 §13 措辞纪律)
//!
//! 本模块防的是「不可信数据在**输出点**被解释为代码或结构」。它**不清洗
//! 输入**(OWASP 现行口径:输入侧「清洗」不是 XSS / 注入的防治手段),不做
//! 语义校验,不防逻辑漏洞。上下文分工(URL → `std.encode.URL_ENCODE`、
//! 标记 → [`html_escape`]、富 HTML → `HTML_SANITIZE`)是**规范性**的,三者
//! 互不替代 —— 选错上下文的转义不是保守,是错误。
//!
//! ## 为什么全员 R2
//!
//! 业主 2026-10-03 裁决:`std.sanitize` 是旗舰特色功能,性能是契约的一部分。
//! 解释器侧字符串与数组构建是超线性的(D11-012 / D12-009 的已归档证据):
//! `+(s, …)` 逐次全量拷贝、`PUSH` 逐次全量拷贝,R1 实现的转义在文档级输入上
//! **必然 O(n²)** —— 与 M5 把 `RANGE` 沉回 R2 同一根因。归层基准
//! (R1 原型 vs R2,四档语料)见 `benches/baseline.txt` M1 段(计划 W-08)。
//! 实现要点:直通 `Value`(不经 `wrap()` / compat,零转换);单趟扫描 +
//! `with_capacity` 预分配;树构建(M3)用索引池与迭代栈,禁止递归。
//!
//! ## 实体表是全表,不是半表
//!
//! `entities` 由生成器从 WHATWG `entities.json` 官方数据产出(数据文件
//! 不入库,生成器入库 —— `src/bin/gen-entities.rs`)。半张表在安全语境下
//! 不是「documented 局限」而是**调用方拿到的错误数据**(`&copy;` 原样穿过),
//! 这是 D12-004「不做半张表」教训在安全语义下的加倍成立。未知命名实体
//! **原样保留**是 HTML5 自身的容错行为;数字引用按 WHATWG 规则映射
//! (越界 / 代理区 → U+FFFD,溢出有检查,不得 panic)。

pub(crate) mod css;
pub(crate) mod entities;
pub(crate) mod filter;
pub(crate) mod serialize;
pub(crate) mod tokenize;
pub(crate) mod tree;

use crate::{ModuleSpec, StdFn};
use wlwl_error::ErrorCode;
use wlwl_value::{Outcome, StdHost, Value};

pub static SPEC: ModuleSpec = ModuleSpec {
    path: "wlwl:std.sanitize",
    functions: &[
        ("HTML_ESCAPE", html_escape as StdFn),
        ("HTML_UNESCAPE", html_unescape as StdFn),
        ("HTML_SANITIZE", html_sanitize as StdFn),
        ("HTML_SANITIZE_SCRIPT", html_sanitize_script as StdFn),
        ("CSS_ESCAPE_IDENT", css_escape_ident as StdFn),
        ("CSS_ESCAPE_STRING", css_escape_string as StdFn),
        ("HTML_SANITIZE_CSS", html_sanitize_css as StdFn),
        ("HTML_SANITIZE_URL", html_sanitize_url as StdFn),
    ],
};

fn arity(host: &mut dyn StdHost, name: &str, got: usize, want: usize) -> wlwl_error::WlwlError {
    host.diag(
        ErrorCode::E0022,
        format!("{name}: function expects {want} argument(s), got {got}"),
    )
}

fn type_err(host: &mut dyn StdHost, name: &str, got: &Value) -> wlwl_error::WlwlError {
    host.diag(
        ErrorCode::E0030,
        format!("{name}: expected string, got {}", crate::value_kind(got)),
    )
}

/// `HTML_ESCAPE(data) -> STRING`:标记上下文转义(HTML 文本节点与**双引号**
/// 属性值,HTML5 同口径)。转义集恰为 `& < > " '` 五个 ASCII 字符
/// (`'` → `&#39;`,旧渲染器兼容口径);非 ASCII 码点逐字节原样保留。
/// 未加引号的属性值不在契约内 —— 那是调用方产出的畸形 HTML,不是转义能救的。
pub fn html_escape(host: &mut dyn StdHost, args: Vec<Value>) -> wlwl_error::WlwlResult<Outcome> {
    if args.len() != 1 {
        return Err(arity(host, "HTML_ESCAPE", args.len(), 1));
    }
    let Value::String(s) = &args[0] else {
        return Err(type_err(host, "HTML_ESCAPE", &args[0]));
    };
    Ok(Outcome::normal(Value::String(escape_str(s))))
}

/// 转义核心(纯函数,供单测与 `StdFn` 包装共用)。单趟扫描,输出一次分配:
/// 容量取「输入字节长 + 16」—— 五个转义里膨胀最大的是单字符 → 6 字节,但
/// 纯文本段占绝对多数,`+16` 的过分配远好于二次分配;最坏情况(全 `&`)由
/// `String` 的倍增兜底,仍是一次线性摊销。
pub(crate) fn escape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// `HTML_SANITIZE_SCRIPT(value) -> STRING`:把一个值序列化成**可安全内联进
/// `<script>` 的 inert 数据块**,返回完整元素
/// `<script type="application/json">…</script>`。
///
/// **为什么收整个元素而不是裸串**(见规范 §13.4):只暴露「转义裸串」的成员时,
/// 调用方可以忘记调、可以只转一半、可以转完又拼回去 —— 那它提供的安全感和裸拼
/// 字符串没有区别。收**值**、由本成员自己 `STRINGIFY` + 加固 + 包壳,
/// 「忘记加固」这个失败模式就**不存在**,而不是靠文档提醒。
///
/// **为什么不是 `JS_ESCAPE_*`**:OWASP 的首选根本不是转义,是 `application/json`
/// 这个 inert 容器本身;通用 JS 字面量转义剩下的用武之地(`onclick="f('…')"`)
/// 已被 `HTML_SANITIZE` 整条剥掉事件处理器属性覆盖掉。裁决见 `ADR-0030` D2。
///
/// **全函数**:加固把 `<` 全部消掉之后,输出里唯一的 `<` 是本成员自己写的开标签,
/// 任何输入都无法终止 script data 状态 ⇒ **没有任何值能让它出错**。
///
/// ⚠ **字典的键也在「值」之内**(审计 SR-019):语言层允许三种键(§2.1
///   `STRING` / `INTEGER` / `INSTANCE`),而共享的 std 边界
///   (`crate::json::value_to_json`)**只收 `STRING` 键** ⇒ 含整数键的字典
///   (一个**合法值**!)会拿到原生诊断 `E0030` ⇒ 违 §13.4 的硬承诺。
///   ⇒ 本成员**本地**把非 `STRING` 键序列化成 JSON 对象键(见
///   [`json_key_text`]),**不动** `std.json` 的共享语义。
pub fn html_sanitize_script(
    host: &mut dyn StdHost,
    args: Vec<Value>,
) -> wlwl_error::WlwlResult<Outcome> {
    if args.len() != 1 {
        return Err(arity(host, "HTML_SANITIZE_SCRIPT", args.len(), 1));
    }
    // ⚠ 键归一在**前**:非 `STRING` 键 ⇒ JSON 对象键(本地规则)⇒ 合法值
    //   不再拿到原生诊断(§13.4「没有任何值能让它出错」)。
    let json = crate::json::value_to_json(&json_key_normalized(&args[0]))
        .map_err(|(code, msg)| host.diag(code, format!("HTML_SANITIZE_SCRIPT: {msg}")))?;
    let text = serde_json::to_string(&json)
        .map_err(|e| host.diag(ErrorCode::E0071, format!("HTML_SANITIZE_SCRIPT: {e}")))?;
    Ok(Outcome::normal(Value::String(format!(
        "<script type=\"application/json\">{}</script>",
        harden_for_script(&text)
    ))))
}

// ── §13.4 的键归一(审计 SR-019)────────────────────────────────────
//
// 「**失败口径:全函数,且不因内容失败。** …… **没有任何值能让它出错**」
// (规范 §13.4)是**硬承诺** ⇒ 一条「合法值拿到原生诊断」的路都堵不住 ⇒
// 只能**修实现**。
//
// 语言层的字典键域是**封闭**的三型(§2.1):`STRING` / `INTEGER` / `INSTANCE`
// (`wlwl-eval` 的 `dict_key_type_gate` 就放行这三型)⇒ 「含整数键的字典」是
// 一个**合法值**。而 JSON 对象键**只能是字符串** ⇒ 键必须被**序列化**成
// 文本,而不是被拒。
//
// ⚠ **本轮只修 sanitize 侧**:`crate::json::value_to_json` 是 `std.json`
//   (`STRINGIFY` / `PARSE`)等**共享**的,改它的语义会改掉 `std.json` 的
//   可观察行为 ⇒ 键归一是**本成员本地**的一层。

/// 一个字典键的 **JSON 对象键**文本(§2.1 的三型键)。
///
/// | 键 | JSON 对象键 | 理由 |
/// |---|---|---|
/// | `STRING` | 原样 | 既有行为**一字不变** |
/// | `INTEGER` | 十进制文本(`1` ⇒ `"1"`) | JSON 无整数键 ⇒ 用十进制文本 |
/// | `INSTANCE` | 实例的 **display 文本**(`<C instance>[2 fields]`) | JSON 无实例 |
///
/// ⚠ **为什么实例用 display 文本**(JSON 无对应物,必须自己定一个形态):
///
/// 1. **恒等 / 确定性**:同一输入**恒等**输出(跑两次逐字节相同)—— display
///    文本只由「类名 + 字段数」决定,不含任何随运行变化的成分;
/// 2. **不泄露内存地址**:display 文本里没有地址(刻意不用 `Rc::as_ptr` ——
///    地址既不可复现,又是信息泄露);
/// 3. **不让任何值失败**:渲染永不失败(§13.4 的硬承诺)。
///
/// ⚠ 域外键(理论上进不来 —— 键域是封闭的三型)⇒ `None` ⇒ 原样保留,
///   让下游照旧报既有诊断。
fn json_key_text(k: &Value) -> Option<String> {
    match k {
        Value::String(s) => Some(s.clone()),
        Value::Integer(i) => Some(i.to_string()),
        Value::Instance { .. } => Some(k.display()),
        _ => None,
    }
}

/// 在**本对象内**取一个未被占用的键文本。
///
/// ⚠ **为什么需要它**:两个**不同**的实例(同类、同字段数)的 display 文本
///   相同 ⇒ 若都直接用 display 文本,JSON 对象里会出现**重复键** ⇒ 解析时
///   后者覆盖前者 ⇒ **数据丢失**。⇒ 后出现者追加 `#2` / `#3`…
///
/// ⚠ **字符串键优先**:字符串键的文本**一字不动**(既有行为),冲突由
///   非字符串键让位。
fn unique_key_text(base: &str, taken: &mut Vec<String>) -> String {
    if !taken.iter().any(|t| t == base) {
        taken.push(base.to_string());
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let cand = format!("{base}#{n}");
        if !taken.iter().any(|t| t == &cand) {
            taken.push(cand.clone());
            return cand;
        }
        n += 1;
    }
}

/// 键归一:把字典的**非 `STRING` 键**改写成字符串键。
///
/// ⚠ **只改键**;值那一侧一个字都不动 ⇒ 值侧的可接受性与既有诊断
///   (闭包等非数据值 ⇒ `E0030`)逐字不变。
fn json_key_normalized(v: &Value) -> Value {
    match v {
        Value::Array(items) => Value::Array(items.iter().map(json_key_normalized).collect()),
        Value::Dict(inner) => {
            let entries = inner.entries();
            // ① 字符串键**先**占位(它们的文本一字不动)。
            let mut taken: Vec<String> = entries
                .iter()
                .filter_map(|(k, _)| match k {
                    Value::String(s) => Some(s.clone()),
                    _ => None,
                })
                .collect();
            let mut out = Vec::with_capacity(entries.len());
            for (k, val) in entries {
                let val = json_key_normalized(val);
                match k {
                    // 字符串键:文本**一字不动**(既有行为)—— 它已在 `taken` 占位。
                    Value::String(s) => out.push((Value::String(s.clone()), val)),
                    _ => match json_key_text(k) {
                        Some(base) => {
                            let text = unique_key_text(&base, &mut taken);
                            out.push((Value::String(text), val));
                        }
                        // 域外键 ⇒ 原样保留(下游照旧报既有诊断)。
                        None => out.push((k.clone(), val)),
                    },
                }
            }
            Value::dict(out)
        }
        // `OK(v)` 仍是一层包装(边界会解包它)⇒ 键归一进内层。
        Value::Ok(inner) => Value::Ok(Box::new(json_key_normalized(inner))),
        other => other.clone(),
    }
}

/// 把 JSON 文本加固到可安全内联进 `<script>`(规范 §13.4)。
///
/// **只转 OWASP 点名的五个字符**:`<` `>` `&` U+2028 U+2029。JSON 自身的
/// `\"` `\\` 与控制字符转义已由 `STRINGIFY` 负责,这里**不重复**。
///
/// 关键在于 `<` 被消掉:HTML 的 script data 状态机靠 `<` 转移
/// (double escaped / escaped 态),一旦数据里没有 `<`,任何字符串都无法把解析器
/// 带出 script data。U+2028 / U+2029 是 ES2019 起的**行终止符**,在
/// `JSON.parse` 之外的旧解析器与部分工具链里会截断源码。
///
/// 单趟扫描 + 一次分配,与 [`escape_str`] 同款形状;五个替换里膨胀最大的是
/// 1 字符 → 6 字节。
pub(crate) fn harden_for_script(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for ch in s.chars() {
        match ch {
            '<' => out.push_str("\\u003C"),
            '>' => out.push_str("\\u003E"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            other => out.push(other),
        }
    }
    out
}

// ── CSS 上下文(规范 §13.5 · ADR-0030 D1)────────────────────────────
//
// 两个转义器逐条照抄 **CSSOM §"Common Serializing Idioms"** 的
// 「serialize an identifier」与「serialize a string」,不是自创规则。
//
// ⚠ **版本选择**:CSSOM 的这两条算法改过。2013 WD 版对 U+0000 是
// **抛 `InvalidCharacterError`**,控制字符范围也更宽(`[7f-9f]`);
// **现行版**(W3C REC cssom-1)是 U+0000 → **U+FFFD**、控制字符取
// `[1-1f]` + `U+007F`。本实现跟**现行版**,契约冻结现行版的例子。

/// 「把一个字符转义」= 反斜杠 + 该字符(CSSOM 原文:*escape a character*)。
fn escape_char(c: char, out: &mut String) {
    out.push('\\');
    out.push(c);
}

/// 「按码点转义」= 反斜杠 + **最小位数的小写十六进制** + **一个空格**
/// (CSSOM 原文:*escape a character as code point*)。
///
/// ⚠ 小写与那个空格都是规范的一部分:小写是 `0-9` / `a-f` 明确写死的,
/// 尾随空格是十六进制位数不定时的消歧符 —— 漏了它,`CSS.escape("31")`
/// 与 `CSS.escape("3")` 拼在一起会歧义。
fn escape_codepoint(c: char, out: &mut String) {
    out.push('\\');
    out.push_str(&format!("{:x}", c as u32));
    out.push(' ');
}

/// `CSS_ESCAPE_IDENT(s) -> STRING`:把字符串序列化成**合法的 CSS 标识符**
/// (类名 / `id` / 自定义属性名)。
///
/// CSSOM「serialize an identifier」逐条:
/// 1. U+0000 → U+FFFD;
/// 2. `[\x01-\x1f]` 或 U+007F → 按码点转义;
/// 3. **首字符**是 `[0-9]` → 按码点转义;
/// 4. **第二字符**是 `[0-9]` 且首字符是 `-` → 按码点转义;
/// 5. 首字符是 `-` 且**没有第二字符** → 转义该字符;
/// 6. 上述未命中且(`>= U+0080` 或 `-` `_` `[0-9]` `[A-Z]` `[a-z]`)→ 原样;
/// 7. 否则 → 转义该字符。
pub fn css_escape_ident(
    host: &mut dyn StdHost,
    args: Vec<Value>,
) -> wlwl_error::WlwlResult<Outcome> {
    if args.len() != 1 {
        return Err(arity(host, "CSS_ESCAPE_IDENT", args.len(), 1));
    }
    let Value::String(s) = &args[0] else {
        return Err(type_err(host, "CSS_ESCAPE_IDENT", &args[0]));
    };
    Ok(Outcome::normal(Value::String(css_ident(s))))
}

pub(crate) fn css_ident(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    let only_dash = s.chars().count() == 1;
    for (idx, ch) in s.chars().enumerate() {
        let code = ch as u32;
        if code == 0 {
            out.push('\u{FFFD}');
        } else if (0x01..=0x1f).contains(&code)
            || code == 0x7f
            // 规则 2 / 3 / 4 的动作**相同**(都按码点转义),合成一个分支。
            // 分开写更贴合 CSSOM 的逐条编号,但 clippy `if_same_then_else` 会拦 ——
            // 编号的对应关系写在这里,分支合并不丢信息。
            || (idx == 0 && ch.is_ascii_digit())
            || (idx == 1 && ch.is_ascii_digit() && s.starts_with('-'))
        {
            escape_codepoint(ch, &mut out);
        } else if idx == 0 && ch == '-' && only_dash {
            escape_char(ch, &mut out);
        } else if code >= 0x80 || ch == '-' || ch == '_' || ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else {
            escape_char(ch, &mut out);
        }
    }
    out
}

/// `CSS_ESCAPE_STRING(s) -> STRING`:把字符串序列化成 **CSS 字符串字面量**
/// (两侧带 `"`,内部按 CSSOM「serialize a string」转义)。
///
/// CSSOM 逐条:1. U+0000 → U+FFFD;2. `[\x01-\x1f]` 或 U+007F → 按码点转义;
/// 3. `"` 或 `\` → 转义该字符;4. 其余原样。
/// ⚠ **`'` 不转义** —— CSSOM 原文注明:字符串**总是**用 `"` 序列化,所以
/// 单引号没有转义的必要。这条容易凭直觉写成「引号都转」,契约里点名。
pub fn css_escape_string(
    host: &mut dyn StdHost,
    args: Vec<Value>,
) -> wlwl_error::WlwlResult<Outcome> {
    if args.len() != 1 {
        return Err(arity(host, "CSS_ESCAPE_STRING", args.len(), 1));
    }
    let Value::String(s) = &args[0] else {
        return Err(type_err(host, "CSS_ESCAPE_STRING", &args[0]));
    };
    Ok(Outcome::normal(Value::String(css_string(s))))
}

pub(crate) fn css_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    out.push('"');
    for ch in s.chars() {
        let code = ch as u32;
        if code == 0 {
            out.push('\u{FFFD}');
        } else if (0x01..=0x1f).contains(&code) || code == 0x7f {
            escape_codepoint(ch, &mut out);
        } else if ch == '"' || ch == '\\' {
            escape_char(ch, &mut out);
        } else {
            out.push(ch);
        }
    }
    out.push('"');
    out
}

/// `HTML_SANITIZE_URL(u) -> STRING`:`ERR([kind: SanitizeError, …])`。
///
/// URL 归一(剥首尾控制字符与空白)+ scheme 判定,**判定复用
/// `filter::scheme_allowed`** —— 另写一份就会出现「净化器放行、独立成员拒绝」
/// 的分裂,而分裂意味着其中一处是错的。
///
/// **失败口径与 `HTML_SANITIZE` 不同族**:后者**永不因内容失败**(否则是 DoS 面,
/// 它有 81 条冻结契约);本成员收的是**一个值**,「这个 URL 不能放进 `href`」
/// 有明确业务含义,必须让调用方看见,故报 `ERR` 而不是静默返回空串。
///
/// ⚠ **不做大小写归一、不做百分号编码**:路径是大小写敏感的,
/// 把它小写化会**改错资源**;百分号编码是 URL 上下文自己的事
/// (`std.encode.URL_ENCODE`)。本成员只做**安全判定需要**的那一步归一。
pub fn html_sanitize_url(
    host: &mut dyn StdHost,
    args: Vec<Value>,
) -> wlwl_error::WlwlResult<Outcome> {
    if args.len() != 1 {
        return Err(arity(host, "HTML_SANITIZE_URL", args.len(), 1));
    }
    let Value::String(u) = &args[0] else {
        return Err(type_err(host, "HTML_SANITIZE_URL", &args[0]));
    };
    let schemes = filter::default_url_schemes();
    if !filter::scheme_allowed(u, &schemes) {
        // 只回**取出来的 scheme**,不回显整个 URL —— 后者可能正是攻击载荷,
        // 回显进日志等于替攻击者扩散它。
        let scheme = u
            .trim_matches(|c: char| c <= ' ')
            .to_ascii_lowercase()
            .split(':')
            .next()
            .unwrap_or("")
            .to_string();
        return Ok(Outcome::normal(Value::Err(Box::new(Value::dict(vec![
            (
                Value::String("kind".into()),
                Value::String("SanitizeError".into()),
            ),
            (Value::String("scheme".into()), Value::String(scheme)),
        ])))));
    }
    Ok(Outcome::normal(Value::String(
        u.trim_matches(|c: char| c <= ' ').to_string(),
    )))
}

/// `HTML_SANITIZE_CSS(text) -> STRING`:`ERR([kind: SanitizeError])`。
///
/// OWASP CSS 上下文的**第一句**是 allowlist,转义只是补充 ⇒ 本成员先于两个
/// `CSS_ESCAPE_*` 落地(规范 §13.5)。
///
/// 两条**分开**的失败口径:
/// * 属性不在白名单 → **静默丢弃**,产出里看不到它。那是白名单正常工作。
/// * 命中拒绝构造(`@import` / `expression(` / `javascript:` / `behavior` /
///   `-moz-binding` / **任意 `url(`**)→ 整个输入判为攻击,报 `ERR`。
///   让调用方看见「这**是**攻击」与「只是没匹配上」是两回事。
///
/// ⚠ **任意 `url(` 一律拒**,不做「URL 看着安全就放行」—— 那需要解析
/// `url()` 完整语法 + `data:` 的 MIME 白名单,是**另一个成员**的事;在这里
/// 它只会变成一个看起来能用的漏洞。能取 `url()` 的属性也**一律不在白名单**
/// (`background` / `cursor` / `content` / `filter` / `src` …),不靠单点防御。
pub fn html_sanitize_css(
    host: &mut dyn StdHost,
    args: Vec<Value>,
) -> wlwl_error::WlwlResult<Outcome> {
    if args.len() != 1 {
        return Err(arity(host, "HTML_SANITIZE_CSS", args.len(), 1));
    }
    let Value::String(s) = &args[0] else {
        return Err(type_err(host, "HTML_SANITIZE_CSS", &args[0]));
    };
    match css::sanitize_css(s) {
        Ok(out) => Ok(Outcome::normal(Value::String(out))),
        Err(()) => Ok(Outcome::normal(Value::Err(Box::new(Value::dict(vec![(
            Value::String("kind".into()),
            Value::String("SanitizeError".into()),
        )]))))),
    }
}

/// `HTML_UNESCAPE(data) -> STRING`:HTML 实体解码,**全表**(WHATWG 官方数据,
/// 生成器产出)。语义见规范 §13.1 与模块文档 —— 要点:命名实体分号形式优先,
/// legacy 子集允许缺分号且按**最长前缀**匹配(HTML5 文本行为,`&copyx` →
/// `©x`);数字引用按 WHATWG 规则映射(越界 / 代理区 → U+FFFD,溢出有检查);
/// 未知命名实体**原样保留**。
pub fn html_unescape(host: &mut dyn StdHost, args: Vec<Value>) -> wlwl_error::WlwlResult<Outcome> {
    if args.len() != 1 {
        return Err(arity(host, "HTML_UNESCAPE", args.len(), 1));
    }
    let Value::String(s) = &args[0] else {
        return Err(type_err(host, "HTML_UNESCAPE", &args[0]));
    };
    Ok(Outcome::normal(Value::String(entities::decode(s))))
}

/// `HTML_SANITIZE(data, policy?) -> STRING`:富 HTML 白名单净化(旗舰成员)。
///
/// 形态:容错解析(tokenize)→ 树构建(白名单子集 tree-construction)→
/// 白名单过滤 → 序列化。违规标签删除而非转义;raw-text / 外来内容整棵
/// 删除;`policy` 缺省为保守策略(§13.2),形态不符 `E0030` 带名。
/// **安全不变量:重解析幂等**(`SANITIZE(SANITIZE(x, p), p) == SANITIZE(x, p)`,
/// W-12 测试守护);**不承诺**与浏览器解析逐位一致(§13.2 已登记差异)。
/// 性能:三趟各 O(n),深嵌套迭代栈(病态契约),基准见 baseline.txt M3 段。
pub fn html_sanitize(host: &mut dyn StdHost, args: Vec<Value>) -> wlwl_error::WlwlResult<Outcome> {
    if args.is_empty() || args.len() > 2 {
        // 不用共享的 `arity()`:它的模板恒为「expects {want} argument(s)」,
        // 而本成员的 `policy` 可省 —— 照搬会对着合法的单参调用说「expects 2」。
        return Err(host.diag(
            ErrorCode::E0022,
            format!(
                "HTML_SANITIZE: function expects 1 or 2 argument(s), got {}",
                args.len()
            ),
        ));
    }
    let Value::String(src) = &args[0] else {
        return Err(type_err(host, "HTML_SANITIZE", &args[0]));
    };
    let policy = match args.get(1) {
        None => filter::Policy::default(),
        // policy 形态错必须**说 policy**:`type_err` 是给 data 用的
        // 「expected string」模板,用在 policy 上会指错参数(W-13 契约表
        // 当场抓到 `[1, 2]` 报 "expected string, got array")。
        Some(v @ Value::Dict(_)) => filter::parse_policy(host, v)?,
        Some(other) => {
            return Err(host.diag(
                ErrorCode::E0030,
                format!(
                    "HTML_SANITIZE: policy must be a DICT, got {}",
                    crate::value_kind(other)
                ),
            ))
        }
    };
    let tokens = tokenize::tokenize(src);
    let mut tree = tree::build(tokens);
    filter::filter_tree(&mut tree, &policy);
    let mut out = String::with_capacity(src.len() + 16);
    serialize::serialize(&tree, &mut out);
    Ok(Outcome::normal(Value::String(out)))
}

#[cfg(test)]
mod tests {
    use super::entities::decode as unescape_str;
    use super::escape_str;
    use super::{filter, harden_for_script, serialize, tokenize, tree};

    // ── escape ── 期望值取自规范 §13.1 的映射表,不是实现输出。

    #[test]
    fn escape_five_characters() {
        assert_eq!(escape_str("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&#39;");
        assert_eq!(escape_str("\"'\""), "&quot;&#39;&quot;");
    }

    #[test]
    fn escape_passes_non_ascii_through() {
        // 非 ASCII 原样 —— 转义集就是五个 ASCII 字符。
        assert_eq!(escape_str("héllo 世界 🌍"), "héllo 世界 🌍");
        assert_eq!(escape_str(""), "");
    }

    #[test]
    fn escape_is_idempotent_safe_input() {
        // 无特殊字符的串转义一次与两次结果相同(有 & 的串不成立 —— 那正是
        // 「转义后不要再转义」的原因,也是 roundtrip 只定义在 UNESCAPE∘ESCAPE
        // 上的原因)。
        assert_eq!(escape_str("plain"), escape_str(&escape_str("plain")));
    }

    // ── unescape ── 全表 / legacy 最长前缀 / 数字引用 / 字面量回退。

    #[test]
    fn unescape_full_table_entities() {
        // 全表口径:&copy; 必须正确解码(半表提案的反例)。
        assert_eq!(unescape_str("&lt;b&amp;&copy; &#65;&#x41;"), "<b&© AA");
        // 双码点实体。
        assert_eq!(unescape_str("&NotNestedGreaterGreater;"), "⪢̸");
    }

    #[test]
    fn unescape_legacy_longest_prefix() {
        // HTML5 文本行为:legacy 名缺分号也解码,按最长前缀。
        assert_eq!(unescape_str("&copyx"), "©x");
        assert_eq!(unescape_str("&copyz;"), "©z;");
        assert_eq!(unescape_str("&amp"), "&");
        // 分号形式优先。
        assert_eq!(unescape_str("&amp;"), "&");
        // notin;是分号实体,not 是 legacy —— 两者都要能解。
        assert_eq!(unescape_str("&notin;"), "∉");
        assert_eq!(unescape_str("&not"), "¬");
    }

    #[test]
    fn unescape_unknown_named_entity_is_verbatim() {
        assert_eq!(unescape_str("&unknownent;"), "&unknownent;");
        assert_eq!(unescape_str("&Dummy;"), "&Dummy;");
        assert_eq!(unescape_str("&;"), "&;");
        assert_eq!(unescape_str("&"), "&");
        assert_eq!(unescape_str("100% & up"), "100% & up");
    }

    #[test]
    fn unescape_numeric_references() {
        assert_eq!(unescape_str("&#65;"), "A");
        assert_eq!(unescape_str("&#x41;"), "A");
        assert_eq!(unescape_str("&#X41;"), "A");
        assert_eq!(unescape_str("&#x1F600;"), "\u{1F600}");
        // 双重编码不发生:数字引用解出的 '&' **不再**被二次解码。
        assert_eq!(unescape_str("&#38;amp;"), "&amp;");
        // 越界 / 代理区 / 0 → U+FFFD(WHATWG 规则),不 panic。
        assert_eq!(unescape_str("&#x110000;"), "\u{FFFD}");
        assert_eq!(unescape_str("&#0;"), "\u{FFFD}");
        assert_eq!(unescape_str("&#xD800;"), "\u{FFFD}");
    }

    #[test]
    fn unescape_numeric_windows1252_mapping() {
        // 0x80–0x9F 段走 WHATWG 的 windows-1252 映射表。
        assert_eq!(unescape_str("&#151;"), "—"); // 0x97 → U+2014
        assert_eq!(unescape_str("&#128;"), "€"); // 0x80 → U+20AC
                                                 // 缺项(0x81 等)→ U+FFFD。
        assert_eq!(unescape_str("&#129;"), "\u{FFFD}");
    }

    #[test]
    fn unescape_malformed_is_verbatim_prefix() {
        // `&#` 无数字 → 字面量;后续内容正常处理。
        assert_eq!(unescape_str("&#;x"), "&#;x");
        assert_eq!(unescape_str("&#x;"), "&#x;");
        assert_eq!(unescape_str("&#"), "&#");
    }

    #[test]
    fn roundtrip_theorem_holds() {
        // §13.1:HTML_UNESCAPE(HTML_ESCAPE(s)) == s 对一切 s 成立。
        for s in [
            "a<b>&\"'",
            "héllo 世界 🌍",
            "&amp; &lt; &copy; &#65;",
            "",
            "&&&>>>\"\"'''",
        ] {
            assert_eq!(unescape_str(&escape_str(s)), s);
        }
    }

    // ── sanitize ── 走与成员同一条流水线(tokenize → build → filter →
    // serialize),缺省策略。**期望值是人工裁定的输出,不是实现回读。**

    fn sanitize_default(src: &str) -> String {
        let tokens = tokenize::tokenize(src);
        let mut tree = tree::build(tokens);
        filter::filter_tree(&mut tree, &filter::Policy::default());
        let mut out = String::with_capacity(src.len() + 16);
        serialize::serialize(&tree, &mut out);
        out
    }

    #[test]
    fn sanitize_keeps_siblings_after_a_dropped_raw_text() {
        // D13-003 回归:tokenizer 吞掉 `</script>` 不发 End,若树构建不在
        // 收到 RawText 时弹栈,后续内容会挂进被整删的 script 里一并消失。
        assert_eq!(
            sanitize_default("<b>x</b><script>evil</script>after"),
            "<b>x</b>after"
        );
        // 未闭合的 raw-text 吞到串尾(HTML5 同款),其后无内容可丢。
        assert_eq!(sanitize_default("<b>x</b><script>evil"), "<b>x</b>");
        // 多个 raw-text 交替,每个都不能吃掉它的后继。
        assert_eq!(
            sanitize_default("<b>1</b><style>a{}</style><i>2</i><script>b</script><u>3</u>"),
            "<b>1</b><i>2</i><u>3</u>"
        );
    }

    #[test]
    fn sanitize_keeps_content_of_unwrapped_elements() {
        // D13-005 回归:非白名单元素是「拆壳留内容」(unwrap),不是整删。
        // 挂载点算错时这层内容会静默消失(两代错法分别表现为:整段丢失 /
        // 被踢到元素外面)。
        assert_eq!(sanitize_default("<div onclick=\"x\">y</div>"), "y");
        assert_eq!(sanitize_default("<table><td>x</td></table>"), "x");
        // 拆壳保内容的同时,保留标签的嵌套结构不能被拆坏。
        assert_eq!(sanitize_default("<div><b>x</b></div>"), "<b>x</b>");
        assert_eq!(
            sanitize_default("<section><p>a</p><ul><li>b</li></ul></section>"),
            "<p>a</p><ul><li>b</li></ul>"
        );
        // 未知属性随拆壳一并消失,但内容留下。
        assert_eq!(sanitize_default("<span class=\"c\" id=\"i\">t</span>"), "t");
    }

    #[test]
    fn sanitize_drops_noembed_with_content() {
        // D13-004 回归:规范 §13.2 把 noembed 列入 raw-text 整删集,实现漏了
        // 会让它的 raw-text 正文被当标记解析(mXSS 面)。
        assert_eq!(
            sanitize_default("<noembed><b>x</b></noembed>after"),
            "after"
        );
        assert_eq!(sanitize_default("<NOEMBED>x</NOEMBED>"), "");
    }

    #[test]
    fn plaintext_is_unwrapped_not_dropped() {
        // D13-008 回归:规范 §13.2 的整删集只列 8 个 raw-text 元素,`plaintext`
        // 不在其中,且明写「按普通文本处理」⇒ 拆壳留内容,不是整删。
        // (浏览器把 `<plaintext>` 之后全部当文本,本成员不复制该行为 ——
        //  已登记的解析差分;但也不能因此把用户内容整段丢掉。)
        assert_eq!(sanitize_default("<plaintext>hello"), "hello");
        assert_eq!(sanitize_default("<b>a</b><plaintext>b"), "<b>a</b>b");
        // 拆壳不削弱安全性:其内的危险元素照常按各自规则处置。
        assert_eq!(sanitize_default("<plaintext><script>alert(1)</script>"), "");
        assert_eq!(
            sanitize_default("<plaintext><img src=x onerror=alert(1)>"),
            ""
        );
        assert_eq!(
            sanitize_default("<plaintext><a href=\"javascript:alert(1)\">x</a>"),
            "<a>x</a>"
        );
    }

    /// [v0.11.3 M7 / addendum-13 W-02] `harden_for_script` 纯函数单测。
    ///
    /// ⚠ 期望值全部用 **ASCII 转义字面量**拼,不把不可见字符敲进源码 ——
    /// 这批测试的第一版正是栽在这里(`&` / U+2028 的期望值写成「看起来像空格」的
    /// 字符,渲染上完全分不出)。
    #[test]
    fn harden_for_script_escapes_exactly_the_five_owasp_characters() {
        // OWASP 点名的五个:`<` `>` `&` U+2028 U+2029。
        assert_eq!(harden_for_script("<"), "\\u003C");
        assert_eq!(harden_for_script(">"), "\\u003E");
        assert_eq!(harden_for_script("&"), "\\u0026");
        assert_eq!(harden_for_script("\u{2028}"), "\\u2028");
        assert_eq!(harden_for_script("\u{2029}"), "\\u2029");

        // ⚠ **只转这五个** —— JSON 自身的 `\"` `\\` 由 STRINGIFY 负责,这里不动。
        assert_eq!(harden_for_script("\\\""), "\\\"");
        assert_eq!(harden_for_script("\\\\"), "\\\\");

        // 幂等性:输出里已无任何待转字符,再跑一遍应当不变。
        let once = harden_for_script("</script>&a\u{2028}b");
        assert_eq!(harden_for_script(&once), once);

        // 空串与纯 ASCII 是恒等(除五个字符外)。
        assert_eq!(harden_for_script(""), "");
        assert_eq!(harden_for_script("abc123"), "abc123");
    }

    // ── §13.4 键归一(审计 SR-019)────────────────────────────────
    //
    // 「**没有任何值能让它出错**」⇒ 含 `INTEGER` / `INSTANCE` 键的字典是
    // **合法值** ⇒ 必须被**序列化**成 JSON 对象键,而不是被拒。

    use super::{json_key_normalized, json_key_text, unique_key_text};
    use wlwl_value::Value;

    #[test]
    fn script_integer_key_becomes_decimal_text() {
        assert_eq!(
            json_key_text(&Value::Integer(1)),
            Some("1".to_string()),
            "an INTEGER key must serialize to its decimal text"
        );
        assert_eq!(json_key_text(&Value::Integer(-42)), Some("-42".to_string()));
    }

    #[test]
    fn script_string_key_is_untouched() {
        assert_eq!(
            json_key_text(&Value::String("a".into())),
            Some("a".to_string())
        );
    }

    #[test]
    fn script_key_normalization_keeps_insertion_order_and_texts() {
        let v = Value::dict(vec![
            (Value::String("b".into()), Value::Integer(1)),
            (Value::Integer(2), Value::String("x".into())),
            (Value::String("a".into()), Value::Integer(3)),
        ]);
        let norm = json_key_normalized(&v);
        let keys: Vec<String> = norm
            .as_dict_entries()
            .expect("normalized value is a dict")
            .iter()
            .map(|(k, _)| k.display())
            .collect();
        // 插入序不变;字符串键一字不动;整数键 ⇒ 十进制文本。
        assert_eq!(
            keys,
            vec!["b".to_string(), "2".to_string(), "a".to_string()]
        );
    }

    #[test]
    fn script_key_conflict_gets_a_deterministic_suffix() {
        let mut taken = vec!["1".to_string()];
        // 字符串键优先 ⇒ 冲突由非字符串键让位。
        assert_eq!(unique_key_text("1", &mut taken), "1#2");
        assert_eq!(unique_key_text("1", &mut taken), "1#3");
        assert_eq!(unique_key_text("2", &mut taken), "2");
    }
}
