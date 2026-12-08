//! [SR-047 / SR-048] **静态层**两条修复的契约测试。
//!
//! 规范基线:`docs/wlwl-spec-reference.md`(v1.0.4 合并镜像)语言核心册
//! **§1.3**(标识符文法)、**§9.2**(IMPORT 的语义)、**§9.6**(模块契约 /
//! 旁路签名文件)、附录 **A.2**(`name_array` 文法)与并发册 **§17.0.1**
//! (宿主挂起点成员的使用约束)。
//!
//! ## 两条分别是什么
//!
//! | # | 缺陷 | 修法 | 判别读数 |
//! |---|---|---|---|
//! | SR-047 | 静态并发分析把**空名单**的 `wlwl:std.*` 导入读成「整模块导入」⇒ 镜像与运行期(`eval_import` 只绑 `names` 里那几条)不符 | 删掉空名单的整模块导入分支 | 静态层:空导入**不得**改写已有的「本地名 → 成员名」映射 |
//! | SR-047 / 裁决 | 静态层按**调用点的拼写**认宿主挂起点成员(`unwrap_or(name)` 兜底)⇒ 对**没导入过**成员的程序给出一条误导性的并发契约诊断（运行期实际报 `E0020` 未定义名字） | 兜底收紧为「**必须真的从 `wlwl:std*` 导入过**」（§10.1） | 静态层:**未导入**的宿主挂起点成员**不再**被报出；导入过的仍被检出 |
//! | SR-048 | `.wll.sig` 条目名解析**过宽**:`EXPORT` 后不要求分隔空白、首字符可以是数字 | 要求 `EXPORT` 后的边界空白 + 名字收窄到**标识符文法** | 签名解析:旧形态**必被拒**,合法形态**照收** |
//!
//! ## 负向验证(静态层用**对照读数**)
//!
//! * **SR-047 ①**:把「空名单整模块导入」分支改回去 ⇒ 「空导入不得改写已有映射」
//!   那条**必红**(空导入会把 `TCP_RECV → SLEEP_ASYNC` 的改名映射覆盖成
//!   `TCP_RECV → TCP_RECV` ⇒ 诊断里报的是**另一个**成员名);
//!   「好程序仍被正确检出」那条**必须保持绿**。
//! * **SR-047 ②**:把兜底改回 `unwrap_or(name)` ⇒ 「未导入的成员不被报出」
//!   那条**必红**(静态层又按拼写认出了未导入的成员);两条对照组**必须保持绿**。
//! * **SR-048**:把名字解析改回旧形态 ⇒ 「旧形态必被拒」那几条**必红**;
//!   「合法签名照收」那几条**必须保持绿**。

use wlwl_parser::parse;
use wlwl_types::{check_concurrency_contract, parse_module_sig, TypeDiagKind};

// ─────────────────────────────────────────────────────────────────────
// SR-047｜空名单的 `wlwl:std.*` 导入**不绑定任何名字**
// ─────────────────────────────────────────────────────────────────────

/// 跑一段源码,返回规则 ① 报出的**成员名**列表(按报告顺序)。
fn rule1_members(src: &str) -> Vec<String> {
    let ast = parse(src, "sr047.wll").expect("fixture must parse");
    let f = check_concurrency_contract(&ast);
    f.diags
        .iter()
        .map(|d| match &d.kind {
            TypeDiagKind::HostSuspendOutsideTask { member } => member.clone(),
            other => panic!("unexpected diag kind: {other:?}"),
        })
        .collect()
}

/// **SR-047 判别性用例**：一条**改名**导入之后跟一条**空名单**导入 ⇒ 空导入
/// **不得**改写已有的「本地名 → 成员名」映射。
///
/// 形状:
/// * `IMPORT("wlwl:std.time", ["SLEEP_ASYNC": "TCP_RECV"])` ⇒ 本地名
///   `TCP_RECV` 指向成员 `SLEEP_ASYNC`;
/// * `IMPORT("wlwl:std.net", [])` ⇒ **空名单 ⇒ 一条都不绑**
///   (规范 §9.2 + 附录 A.2:`name_array` 可以为空,但「空数组」就是空数组,
///   规范里**没有**「整模块导入」这条形态);
/// * 任务体里(更深一层的闭包里)调用 `TCP_RECV(1)` ⇒ 规则 ① 报的那个成员名
///   必须是 `SLEEP_ASYNC`(改名映射说了算)。
///
/// ⚠ **判别性用例**：修前那条空名单分支把**五个**宿主挂起点成员全按
///   「本地名 = 成员名」收下 ⇒ 它把 `TCP_RECV → SLEEP_ASYNC` **覆盖**成
///   `TCP_RECV → TCP_RECV` ⇒ 诊断里报的是**另一个**成员 ⇒ 本例必红。
#[test]
fn an_empty_name_list_import_does_not_rewrite_an_existing_binding() {
    let members = rule1_members(concat!(
        "IMPORT(\"wlwl:std.time\", [\"SLEEP_ASYNC\": \"TCP_RECV\"]);\n",
        "IMPORT(\"wlwl:std.net\", []);\n",
        "SCOPE(FUN(() , SPAWN(FUN(() ,\n",
        "  LET(f, FUN(() , (TCP_RECV(1))));\n",
        "  f()\n",
        "))));",
    ));
    assert_eq!(
        members,
        vec!["SLEEP_ASYNC".to_string()],
        "an empty name list binds nothing — it must not rewrite the \
         'local name → member name' mapping an earlier renamed import \
         established (before the fix the empty-list branch overwrote it with \
         'TCP_RECV → TCP_RECV', so the diagnostic named the wrong member)"
    );
}

/// **对照组（好程序仍被正确检出）**：**正常导入**的宿主挂起点成员，在任务体
/// **之外**（更深一层的闭包里）调用 ⇒ 规则 ① **照报**。
///
/// ⚠ 修前修后都必须绿 —— 这条钉的是「收窄**不得**漏报」。
#[test]
fn a_properly_imported_host_member_is_still_detected() {
    let members = rule1_members(concat!(
        "IMPORT(\"wlwl:std.time\", [\"SLEEP_ASYNC\"]);\n",
        "SCOPE(FUN(() , SPAWN(FUN(() ,\n",
        "  LET(f, FUN(() , (SLEEP_ASYNC(1))));\n",
        "  f()\n",
        "))));",
    ));
    assert_eq!(
        members,
        vec!["SLEEP_ASYNC".to_string()],
        "a properly imported host-suspend member used outside the task body \
         must still be reported"
    );
}

/// **对照组（改名导入仍被正确检出）**：改名形态的导入同样要能触发规则 ①。
#[test]
fn a_renamed_import_is_still_detected() {
    let members = rule1_members(concat!(
        "IMPORT(\"wlwl:std.time\", [\"SLEEP_ASYNC\": \"SA\"]);\n",
        "SCOPE(FUN(() , SPAWN(FUN(() ,\n",
        "  LET(f, FUN(() , (SA(1))));\n",
        "  f()\n",
        "))));",
    ));
    assert_eq!(
        members,
        vec!["SLEEP_ASYNC".to_string()],
        "a renamed import must still map the local name back to the member"
    );
}

/// **对照组（空名单不额外绑任何名字）**：空名单导入之后，用一个**不是**宿主
/// 挂起点成员的名字调用 ⇒ **不报**。
///
/// ⚠ 修前修后都必须绿：空名单导入**从来就不该**凭空多绑名字。
#[test]
fn an_empty_name_list_import_binds_no_extra_member() {
    let members = rule1_members(concat!(
        "IMPORT(\"wlwl:std.time\", []);\n",
        "SCOPE(FUN(() , SPAWN(FUN(() ,\n",
        "  LET(f, FUN(() , (NOT_A_HOST_MEMBER(1))));\n",
        "  f()\n",
        "))));",
    ));
    assert!(
        members.is_empty(),
        "an empty name list must not bind anything — got {members:?}"
    );
}

/// **判别性用例（裁决后的收紧）**：**没导入**就调用宿主挂起点成员 ⇒ 静态层
/// **不再**报规则 ①。
///
/// 依据:语言核心册 **§10.1**「命名空间成员…的名字**必须**经 `IMPORT` 导入」
/// ⇒ 没导入 ⇒ 运行期是 `E0020`（未定义名字）⇒ 静态层**不得**再给一条并发
/// 契约诊断（那会把用户引去修并发，而它真正的错是「没导入」）。
///
/// ⚠ **判别性用例**：兜底 `unwrap_or(name)` 在时 ⇒ 静态层按**调用点的拼写**
///   认出 `SLEEP_ASYNC` ⇒ 报出该成员 ⇒ 本例必红。
///
/// ⚠ 对照（同文件另两条）:**导入过的**仍被正确检出、改名导入仍映射回成员名。
#[test]
fn an_unimported_host_member_is_not_reported() {
    let members = rule1_members(concat!(
        "SCOPE(FUN(() , SPAWN(FUN(() ,\n",
        "  LET(f, FUN(() , (SLEEP_ASYNC(1))));\n",
        "  f()\n",
        "))));",
    ));
    assert!(
        members.is_empty(),
        "a host-suspend member that was never imported must NOT be reported \
         by the static layer — such a program is illegal anyway (the runtime \
         reports E0020 undefined name), and a concurrency-contract \
         diagnostic there misleads the fix; got {members:?}"
    );
}

/// **对照组（收紧后不误伤「正规导入」）**：同一个调用点形状，但**导入过**
/// ⇒ 仍被检出。
///
/// ⚠ 这是收紧的**反向守卫**:收紧的是「有没有导入过」这一条,不是「成员
///   名单」或「嵌套深度」那两条 ⇒ 已导入的程序**一条都不能少报**。
#[test]
fn the_same_call_shape_is_still_reported_when_the_member_was_imported() {
    let members = rule1_members(concat!(
        "IMPORT(\"wlwl:std.time\", [\"SLEEP_ASYNC\"]);\n",
        "SCOPE(FUN(() , SPAWN(FUN(() ,\n",
        "  LET(f, FUN(() , (SLEEP_ASYNC(1))));\n",
        "  f()\n",
        "))));",
    ));
    assert_eq!(
        members,
        vec!["SLEEP_ASYNC".to_string()],
        "the tightening must only remove the 'never imported' false positive — \
         a properly imported host-suspend member used outside the task body \
         must still be reported"
    );
}

// ─────────────────────────────────────────────────────────────────────
// SR-048｜`.wll.sig` 条目名的解析**收紧**
// ─────────────────────────────────────────────────────────────────────

/// **SR-048 判别性用例**：`EXPORT` 后**没有分隔空白** ⇒ **必拒**。
///
/// ⚠ 修前 `strip_prefix("EXPORT")` 不要求边界 ⇒ `EXPORTFOO` 被读成
///   「导出 `FOO`」⇒ **拼写错误被静默改写**（签名是契约：契约里的名字
///   拼错必须响亮地失败，而不是换一个名字继续）。
///
/// **迁移写法**：`EXPORTFOO` ⇒ 改成 `EXPORT FOO`。
#[test]
fn a_signature_entry_without_whitespace_after_export_is_rejected() {
    let err = parse_module_sig("EXPORTFOO : INTEGER", "m.wll.sig")
        .expect_err("`EXPORTFOO` must not be read as `EXPORT FOO`");
    let msg = err.diagnostic().message.to_string();
    assert!(
        msg.contains("whitespace"),
        "the diagnostic must say what is missing — got: {msg}"
    );
    assert_eq!(
        err.diagnostic().code.as_str(),
        "E0010",
        "a malformed signature is a syntax error — no new diagnostic code"
    );
}

/// **SR-048 判别性用例**：条目名的**首字符是数字** ⇒ **必拒**。
///
/// ⚠ 修前只按「字母数字 + `_`」扫 ⇒ `EXPORT 1FOO` 被读成名字 `1FOO`
///   （那不是标识符，是数字字面量）⇒ 同样掩盖拼写错误。
///
/// **迁移写法**：`EXPORT 1FOO` ⇒ 改成 `EXPORT FOO`（把名字改成真正的标识符）。
#[test]
fn a_signature_entry_whose_name_starts_with_a_digit_is_rejected() {
    let err = parse_module_sig("EXPORT 1FOO : INTEGER", "m.wll.sig")
        .expect_err("an export name must be an identifier — it cannot start with a digit");
    let msg = err.diagnostic().message.to_string();
    assert!(
        msg.contains("not a valid export name"),
        "the diagnostic must name the problem — got: {msg}"
    );
    assert_eq!(err.diagnostic().code.as_str(), "E0010");
}

/// **接受面收窄的总账**：下面这些形态**修前**能过、**修后**必拒。
///
/// ⚠ 这是**破坏性变更**（硬约束 #2）⇒ 迁移写法逐条写在注释里。
#[test]
fn the_acceptance_surface_narrowing_is_exactly_this_list() {
    // (旧写法, 迁移写法)
    let narrowed: &[(&str, &str)] = &[
        // ① `EXPORT` 后缺分隔空白。
        ("EXPORTFOO : INTEGER", "EXPORT FOO : INTEGER"),
        // ② `EXPORT` 后缺分隔空白(函数条目同款)。
        (
            "EXPORTadd (INTEGER) : INTEGER",
            "EXPORT add (INTEGER) : INTEGER",
        ),
        // ③ 名字的首字符是数字。
        ("EXPORT 1FOO : INTEGER", "EXPORT FOO : INTEGER"),
        // ④ 名字**只**是数字。
        ("EXPORT 123 : INTEGER", "EXPORT FOO : INTEGER"),
        // ⑤ `EXPORT` 后面**什么都没有**。
        ("EXPORT", "EXPORT FOO : INTEGER"),
    ];
    for (old, migration) in narrowed {
        let err = match parse_module_sig(old, "m.wll.sig") {
            Ok(_) => panic!("`{old}` must be rejected now"),
            Err(e) => e,
        };
        assert_eq!(
            err.diagnostic().code.as_str(),
            "E0010",
            "`{old}` must be a syntax error"
        );
        assert!(
            err.diagnostic()
                .message
                .contains("invalid module signature"),
            "`{old}` must be reported as an invalid module signature"
        );
        // 迁移写法**必须**能过 —— 否则这条收窄就是「把合法的也拒了」。
        parse_module_sig(migration, "m.wll.sig")
            .unwrap_or_else(|e| panic!("the migration for `{old}` must parse: {e}"));
    }
}

/// **对照组（合法签名照收）**：各种合法形态**一条都不能被误伤**。
#[test]
fn well_formed_signature_entries_still_parse() {
    for good in [
        "EXPORT foo : INTEGER",
        "EXPORT foo",
        "EXPORT foo (INTEGER, STRING) : BOOLEAN",
        "EXPORT foo (INTEGER) : ARRAY[STRING]",
        "EXPORT _foo : INTEGER",
        "EXPORT foo2 : DYNAMIC",
        // 注释与空行照旧。
        "# a comment\nEXPORT foo : INTEGER",
        "EXPORT foo : INTEGER # trailing comment",
    ] {
        parse_module_sig(good, "m.wll.sig")
            .unwrap_or_else(|e| panic!("`{good}` must still parse: {e}"));
    }
}

/// **对照组（非 ASCII 标识符照收）**：语言核心册 §1.3 明写
/// 「`letter` 含 Unicode 字母类别(含中文)」「非 ASCII 标识符是合法的」
/// ⇒ 签名里的导出名**同样**可以是中文标识符。
///
/// ⚠ 这条**不**钉「签名比语言更严」——那会拒掉规范**合法**的模块
///   （一致性册 §0.4:「一个实现是一致的,当且仅当它接受所有一致的程序」）。
#[test]
fn a_unicode_identifier_export_name_is_still_accepted() {
    let sig = parse_module_sig("EXPORT 名字 : INTEGER", "m.wll.sig")
        .expect("§1.3: a Unicode identifier is a legal identifier");
    assert!(sig.entries.contains_key("名字"));
}
