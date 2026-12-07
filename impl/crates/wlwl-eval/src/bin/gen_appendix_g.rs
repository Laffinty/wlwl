//! B11 一键生成器:跑这个 binary 把 `crate::registry::BUILTIN_REGISTRY`
//! 渲染到 `docs/appendix_G.md`。
//!
//! 用法 (在 `impl/` 目录下):
//! ```bash
//! cargo run --bin gen-appendix-g -- ../docs/appendix_G.md
//! ```
//!
//! 默认目标路径:**仓根** `docs/appendix_G.md`(由 `CARGO_MANIFEST_DIR` 推导,
//! **不依赖 CWD** —— 见 `default_target()` 的说明与 SR-060)。

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

/// 默认目标路径 = **仓根** `docs/appendix_G.md`。
///
/// ⚠ **SR-060**:原实现用相对 CWD 的 `../docs/appendix_G.md`,于是**换个目录运行
/// 就会静默把副本写到别处** —— 实测在 `impl/crates/wlwl-eval/` 下运行会写出
/// `impl/crates/docs/appendix_G.md`(源码树里的**散落副本**),而**仓根那份不会
/// 被刷新** ⇒ 「改注册表 → 重跑生成器 → 跑 lock test」这条流程可能一直对着
/// **过期副本**工作,却看不出来。⇒ 改为由 `CARGO_MANIFEST_DIR` 推导**绝对路径**
/// (`wlwl-eval` 在 `impl/crates/wlwl-eval` ⇒ 上溯三级到仓根)。
fn default_target() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("docs")
        .join("appendix_G.md")
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    let target = if args.len() > 1 {
        PathBuf::from(&args[1])
    } else {
        default_target()
    };

    let md = wlwl_eval::registry::generate_appendix_g_md();
    if let Some(parent) = target.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            eprintln!("error: create_dir_all({:?}) failed: {}", parent, e);
            return ExitCode::from(2);
        }
    }
    match fs::write(&target, &md) {
        Ok(()) => {
            println!("wrote {} bytes to {}", md.len(), target.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: write({:?}) failed: {}", target, e);
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SR-060：默认目标路径**必须**落在仓根的 `docs/appendix_G.md` 上，且是
    /// **绝对路径** —— 否则换个目录运行就会写到别处（散落副本），仓根那份不刷新。
    #[test]
    fn default_target_is_the_repo_root_appendix_g() {
        let t = default_target();
        assert!(
            t.is_absolute(),
            "default target must be an absolute path (SR-060), got {t:?}"
        );
        assert_eq!(
            t.file_name().and_then(|s| s.to_str()),
            Some("appendix_G.md"),
            "default target must be appendix_G.md, got {t:?}"
        );
        assert_eq!(
            t.parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str()),
            Some("docs"),
            "default target must live in a `docs` directory, got {t:?}"
        );
        // 必须是**仓根**的 docs/ ⇒ 上溯到 `impl` 的上一级 ⇒ 不能落在 impl/ 内部。
        let impl_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .canonicalize()
            .expect("impl dir must exist");
        let docs_dir = t
            .parent()
            .expect("has parent")
            .canonicalize()
            .expect("docs dir exists");
        assert_ne!(
            docs_dir, impl_dir,
            "the default docs dir must be the repo root's docs/, not impl/'s (SR-060)"
        );
    }
}
