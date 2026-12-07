//! SR-024 字节不变守卫 —— `stable_tree` 的 doc-id / 内容哈希**逐字节**不变。
//!
//! 背景:SR-024(静态审计 `docs/plan/wlwl-v0.12.1-static-review-20261128.md:203`)
//! 要求把 `stable.rs` 的「逐节点整子树序列化 + 逐子树重扫」(O(n^2)) 改成自底向上
//! 复用子结果。**可观察行为不许变** —— `hash` 经 `wlwl ast` 以
//! `ast_schema_version "0.4.0"` 对外发布 ⇒ 新实现必须与修复前**逐字节一致**。
//!
//! 下面的 digest 是**修复前**(逐节点整子树序列化)那版实现抓取的基线:每个语料
//! 程序取稳定树全部节点的 `{node_id}\t{hash}` 行,按 `\n` 连接后取 SHA-256。
//! 任何一个节点的内容哈希变了 ⇒ digest 变 ⇒ 本用例红。
//!
//! 集成测试(而非 `src/` 内的 `#[cfg(test)]`)—— 与 `stable_tests.rs` 同理:
//! dev-dep `wlwl_parser` 会把 `wlwl_ast` 编出两份,`Expr` 类型对不上。

use wlwl_ast::stable::{stable_tree, StableNode};

/// (用例名, 源码, 稳定树节点数, 修复前抓取的 digest)
const BASELINE: &[(&str, &str, usize, &str)] = &[
    (
        "let_int",
        "LET(x, 1); PRINT(x);",
        5,
        "43339e2b18e0b817a69edbee4149e87844959630087fd6640a327d4de9d45faa",
    ),
    (
        "let_float",
        "LET(x, 1.5); PRINT(x);",
        5,
        "d636ec5d712f12e5bb46c37fe6a25cbabc01b5eebdeb47333cbe0e8d9d44d124",
    ),
    (
        "let_str",
        "LET(s, \"hi\"); PRINT(s);",
        5,
        "0603eee2785060a49b3358a31fd0f8d6bd0461c78901c2100ddf63594efdd798",
    ),
    (
        "let_bool",
        "LET(b, TRUE); PRINT(b);",
        5,
        "8ffc0529d9706f478202753d4d5d554215004b3722447bdf4a3dd528a3488139",
    ),
    (
        "let_null",
        "LET(n, NULL); PRINT(n);",
        5,
        "2ee132d924e600f9d126204ec6a6c0ae78223b97370b834a5ad0c024c0100d06",
    ),
    (
        "interp",
        "LET(s, \"v=${+(1, 2)}\"); PRINT(s);",
        5,
        "7771d180237e66f7a0ebfc8a129cd1a1574f0da6500dcc42f9fdd73dda304367",
    ),
    (
        "array",
        "LET(a, [1, 2, 3]); PRINT(a);",
        8,
        "b03c7b544e5b2954a03b6bf163c4c26d3990e4f554c6cad1f8d839b82f58bb59",
    ),
    (
        "dict",
        "LET(d, [\"k\": 1]); PRINT(d);",
        7,
        "0c6970d99be7c1dd867fe26445c12e1762ba28c7c5c35bfbc44ba44be5cb32a6",
    ),
    (
        "fun_anon",
        "LET(f, FUN((x), +(x, 1))); PRINT(f(1));",
        9,
        "ccad9ce643b5fe92caddedfb9ba3b409348da389df62f23f6978b20166a32c28",
    ),
    (
        "fun_named",
        "LET(f, FUN(named(x), x)); PRINT(f(1));",
        7,
        "3717e76f3b947118911275d1b91804020dbba54354ef1ea156734082d93dd0fd",
    ),
    (
        "if_else",
        "IF(>(1, 0), PRINT(1), PRINT(2));",
        8,
        "0dc4c27b9d39684fa44e7576b8d9b0e89d0cc8ad66e391b069829ad70b425f81",
    ),
    (
        "while",
        "LET(i, 0); WHILE(<(i, 3), LET(i, +(i, 1)));",
        11,
        "55bde51aaf793cce12f6f2146835429ac4db7d2513c4f8ba337fe26297af925b",
    ),
    (
        "for",
        "FOR(i, [1,2,3], PRINT(i));",
        7,
        "af9199291f42df145e9f40323d9f8696d1d46928910bc7607f5e2bd073b1f150",
    ),
    (
        "return",
        "LET(x, 1); RETURN(x);",
        5,
        "42438b7e06e27850b68ea80b50493a46bc45f96b7854bd3f20f0055c21267ef7",
    ),
    (
        "letpat_array",
        "LET([a, b], [1, 2]); PRINT(a);",
        7,
        "8a15e8c115086ecc9ac8a16382a9cd8ed1213ea17c28fc9a591a60187794da92",
    ),
    (
        "letpat_dict",
        "LET([\"k\": v], [\"k\": 1]); PRINT(v);",
        8,
        "9f3432c9fd861da7869b99b146e40ca7408e56574300fff0081e82f771f3e51e",
    ),
    (
        "letpat_wild",
        "LET(_, 1);",
        2,
        "6e6c510388888c838ec4d8db0336fb774b25be1ea6eff962f6a792ee0142f1cf",
    ),
    (
        "match_arm",
        "MATCH(1, [[1, \"one\"]], \"other\");",
        4,
        "7731cdc595acb1be2305e463541bdf5d747e514e8a2fb07f954ff02e9231723a",
    ),
    (
        "match_dictpat",
        "MATCH([\"k\": 1], [[[\"k\": v], v]], 0);",
        7,
        "f92f31dbe87bb03cab02684b899518d4edfa7a500a7bf5d43d59576fc993e94a",
    ),
    (
        "call_ok",
        "LET(x, OK(1)); PRINT(x);",
        6,
        "4a26392acc3911cb613b1e590a9a7382f57bbfd824a83694783538d7eebb61a5",
    ),
    (
        "call_try",
        "LET(x, TRY(1)); PRINT(x);",
        6,
        "2c643e2649d0ee577500d243bce5e45f2a7064b559b576265c668935b0338609",
    ),
    (
        "call_ordie",
        "LET(x, OR_DIE(1)); PRINT(x);",
        6,
        "b7f5f576ed31d6ab8e3bbc15f720aa1f86f3785b198aaefe3aa2ac555d0a6413",
    ),
    (
        "import",
        "IMPORT(\"wlwl:std.io\", [PRINT]);",
        1,
        "ef826ce7f71f2ba53061cc446122f7288d3703eb9c09e287935249d6392ecaea",
    ),
    (
        "export",
        "EXPORT([foo]);",
        1,
        "c7ce4e263e974085f7a4a58b0432541edcd1e2186bb63e9fbc9e4686f26e957b",
    ),
    (
        "sealed",
        "SEALED([\"add\"]);",
        1,
        "53988e5c0b8826b2258d6b58fc3495f9849198806fa8ffbec15ac1755ce09e86",
    ),
    (
        "multi_stmt",
        "LET(x, 1); LET(y, 2); PRINT(+(x, y));",
        9,
        "2894d3d064ef6837cada60f0d3618d2e9beb036aab456a63ac233f5af0f881ae",
    ),
    (
        "fun_typed",
        "LET(f, FUN((x: INTEGER): INTEGER, x)); PRINT(f(1));",
        7,
        "65a587ba6b5a7e00f03ccdbc2a4236312d417cffe0168d71d8cc4a0510c67fa1",
    ),
    (
        "panic",
        "LET(x, PANIC(\"boom\"));",
        3,
        "07a2f6a03660e1915619e02db970a2ac186bb35b7fb1c1da0d3a0b7f2dc60919",
    ),
    (
        "nested",
        "LET(a, [1, [2, [3]]]); PRINT(a);",
        10,
        "c4206ce548f7701341097e75faf747d061d2462fed6bf647f2ddb2ea48fe5420",
    ),
    (
        "fun_default",
        "LET(f, FUN((x = 1), x)); PRINT(f(2));",
        8,
        "abd965a3fdf9ec3b4e38e72d4a496bd94d2f94e105064eb32e3f0c588d09eae3",
    ),
    (
        "err_expr",
        "LET(x, ERR(1)); PRINT(x);",
        6,
        "b85fa72ae2335d79733b2ba117df7fd11b020d7eb5e0a71bf75ba97e4659b7ac",
    ),
    (
        "break_stmt",
        "WHILE(TRUE, BREAK());",
        3,
        "d1a0a2053332a40c167969ebbf8a459a364dc4fdba81694dae50934bf02ccb4a",
    ),
    (
        "continue_stmt",
        "WHILE(TRUE, CONTINUE());",
        3,
        "89e42b9adc58a927cd0523e110bd4bad29a1054638413976e46f0cc50b140f9b",
    ),
    (
        "block_body",
        "LET(f, FUN((x), LET(a, 1); LET(b, 2); x));",
        8,
        "729e38de070ef3039de8888c0f850c9c07140f2c75c1d9625fee8d3ad6baa56d",
    ),
    (
        "match_no_default",
        "MATCH(1, [[1, \"one\"]]);",
        4,
        "168a8fa7fca98ac7671a3c09363908bf25cbeebfb2ef4a7d5fbd99323f956353",
    ),
    (
        "match_multi",
        "MATCH(1, [[1, \"one\"], [2, \"two\"]], \"other\");",
        5,
        "e5a2ac031f4f76159bd4a4d8ffe128286d59eb029aef1a86958a557f02f02bf5",
    ),
    (
        "let_mut",
        "LET MUT(x, 1); PRINT(x);",
        5,
        "6eae18297ed447b52e5e4964e54a36c69dcd61d2843df8af1326c42d1c193420",
    ),
    (
        "dict_multi",
        "LET(d, [\"k\": 1, \"j\": 2]); PRINT(d);",
        9,
        "b8a8f6d060f60c8b8e5d6a9846464a3debf810bf23004f9ee8c194ca4d472427",
    ),
    (
        "import_alias",
        "IMPORT(\"wlwl:std.io\", [\"PRINT\": \"P\"]);",
        1,
        "ee3b44cccf483ca1bd735ccf4be06058cdd3a77e40d591028d4e558c465a0d83",
    ),
    (
        "export_alias",
        "EXPORT([\"foo\": \"f\"]);",
        1,
        "804359256a0ff3478738fb92441f11a854719839395ecfc9a92d8e230543c2c1",
    ),
    (
        "fun_rest",
        "LET(f, FUN((x, *rest), x)); PRINT(f(1));",
        7,
        "560c6a6b86d0af4c383e6c09ea000df9e79f91ee147307382c2a6e741d398c0f",
    ),
    (
        "return_novalue",
        "RETURN();",
        1,
        "871ff06ddb86a04ca4793709f2446a367511c1951c46ffcc71e0fdb0d9aff379",
    ),
    (
        "interp_multi",
        "LET(s, \"a=${+(1, 2)} b=${+(3, 4)}\"); PRINT(s);",
        5,
        "a79c6238ee7fba6f01c87dc2d9ceda33050b9f4f51e6d8ca70151be51c3cddc5",
    ),
    (
        "fun_return_type",
        "LET(f, FUN((x): INTEGER, x)); PRINT(f(1));",
        7,
        "f235d25662eb02feffff1007f0c42ebbf03c2906f7ce40c60e34e0a525368415",
    ),
    (
        "bounded_type",
        "LET(f, FUN((x: ARRAY[T: Comparable]), x)); PRINT(f(1));",
        7,
        "014eb6093860ff20e7c699b5b965ce89ecb20e14125ba149b89a5e08ddcfebf0",
    ),
    (
        "letpat_dict_multi",
        "LET([\"k\": v, \"j\": w], [\"k\": 1, \"j\": 2]); PRINT(v);",
        11,
        "64b6ae833c09f596cca06ce73febd6ee06f613102c9ebd81b1527afabcbeca59",
    ),
    (
        "nested_fun",
        "LET(f, FUN((x), FUN((y), +(x, y)))); PRINT(f(1));",
        10,
        "fec253b9eceb9665323c352c648658babcc220315a841c70863ab4324e0b00b3",
    ),
    (
        "if_no_else",
        "IF(TRUE, PRINT(1));",
        4,
        "bf9f8ff6586663fe12adafe3b4f8611bf92f9e580b8552ac58349d44580707f4",
    ),
    (
        "for_block",
        "FOR(i, [1,2], LET(a, i); PRINT(a));",
        9,
        "a2ce16902c8d292636f2cea1b475677bf641f7efc3a735d8bf1f32499cdcf76e",
    ),
    (
        "while_block",
        "WHILE(TRUE, LET(a, 1); PRINT(a));",
        7,
        "eb2f8abf59c991b64382e8f5e30cff77d3b7faab4f094b1964f4a5113693179f",
    ),
    (
        "call_multi_args",
        "foo(1, 2, 3);",
        4,
        "3739e940f89941f153ae59e420cd6e514a4f17832b976fe2ef13038d71988359",
    ),
    (
        "str_unicode",
        "LET(s, \"héllo\"); PRINT(s);",
        5,
        "536744a45fdd777435f56cd9b60bbb4ad5a0ca35ab7d2b256bac37f93fe83dbb",
    ),
    (
        "float_whole",
        "LET(x, 1.0); PRINT(x);",
        5,
        "bd53cc9b03de44f485b8cd1130c4ffb4a3eed12e741c877a0270507509920ebf",
    ),
    (
        "big_int",
        "LET(x, 9007199254740993); PRINT(x);",
        5,
        "2e03fff1d36c71ab3e1352a9a986e7f94b161080fd182540116b63bd7a0a9d14",
    ),
    (
        "sealed_multi",
        "SEALED([\"add\", \"mul\"]);",
        1,
        "846f8d491e732b0ea62e7eaceea2031108d1a55e52d2440b3ddb47150e393d4d",
    ),
    (
        "match_dictpat_multi",
        "MATCH([\"k\": 1], [[[\"k\": v, \"j\": w], v]], 0);",
        8,
        "8c840ad75eb664d355518bd33816bc5cdfc9d27c8be7062feef1fa1d5091f04b",
    ),
    (
        "fun_param_type_default",
        "LET(f, FUN((x: INTEGER = 1), x)); PRINT(f(2));",
        7,
        "d0ec53347c1cc1c87f2b5f7da12ca6fa19d337079d4f1e6d53f48101b5fcd87b",
    ),
];

fn collect(n: &StableNode, out: &mut Vec<String>) {
    out.push(format!("{}\t{}", n.node_id, n.hash));
    for c in &n.children {
        collect(c, out);
    }
}

#[test]
fn stable_tree_output_is_byte_identical_to_pre_sr024_baseline() {
    for (name, src, nodes, digest) in BASELINE {
        let ast = wlwl_parser::parse(src, "t.wll").expect("parse failed");
        let tree = stable_tree(&ast, "t.wll");
        let mut rows = Vec::new();
        collect(&tree, &mut rows);
        assert_eq!(
            rows.len(),
            *nodes,
            "corpus {name}: stable node count changed"
        );
        let listing = rows.join("\n");
        assert_eq!(
            &wlwl_ast::sha256::sha256_hex(listing.as_bytes()),
            digest,
            "corpus {name}: doc-id / hash bytes changed"
        );
    }
}
