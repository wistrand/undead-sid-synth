//! Which commits this build is from, for the back of the panel: UNDEADSID_COMMIT, this
//! repository's, and UNDEADSID_CHIP_COMMIT, undead-sid's. Each with a + when the code had
//! changes not committed, and empty when that is not known (no git, a source archive).
//!
//! Always empty for wasm: the page's module is committed, and scripts/release.sh compares it
//! with a fresh build, which a commit in it would never match. Empty too when
//! UNDEADSID_NO_COMMIT is set, as scripts/build-shots.sh does for the page's pictures.

use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("--no-optional-locks").arg("-C").arg(dir).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The commit of the checkout at `root`, if `root` is one itself and not a folder in another.
fn commit(root: &Path) -> Option<String> {
    if !root.join(".git").exists() {
        return None;
    }
    let hash = git(root, &["rev-parse", "--short=7", "HEAD"])?;
    let hash: String = hash.chars().take(7).collect();
    let code = ["crates", "Cargo.toml", "Cargo.lock"];
    // Looked at again after a commit or a change to the code.
    let log = git(root, &["rev-parse", "--git-path", "logs/HEAD"]).map(|path| root.join(path));
    for path in code.iter().map(|path| root.join(path)).chain(log).filter(|path| path.exists()) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let changed = git(root, &["status", "--porcelain", "--", code[0], code[1], code[2]]).is_some_and(|list| !list.is_empty());
    Some(if changed { hash + "+" } else { hash })
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=UNDEADSID_NO_COMMIT");
    let known = std::env::var_os("UNDEADSID_NO_COMMIT").is_none() && std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("wasm32");
    let here = std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default();
    let root = Path::new(&here).join("../..");
    for (name, checkout) in [("UNDEADSID_COMMIT", root.clone()), ("UNDEADSID_CHIP_COMMIT", root.join("../undead-sid"))] {
        let commit = if known { commit(&checkout) } else { None };
        println!("cargo:rustc-env={name}={}", commit.unwrap_or_default());
    }
}
