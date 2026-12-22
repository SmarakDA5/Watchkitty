use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=MPV_DIR");
    println!("cargo:rerun-if-env-changed=LIBMPV_DIR");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "android" {
        // Desktop crate is not intended to link libmpv on Android; Android uses crates/watchkitty-jni.
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()));

    // 1. Explicit env override or vendored Windows package.
    let mut candidate_dirs: Vec<PathBuf> = [
        env::var_os("MPV_DIR").map(PathBuf::from),
        env::var_os("LIBMPV_DIR").map(PathBuf::from),
        Some(manifest_dir.join("third_party").join("libmpv")),
    ]
    .into_iter()
    .flatten()
    .collect();

    if target_os == "windows" {
        candidate_dirs.push(PathBuf::from(r"C:\msys64\ucrt64\lib"));
    } else if target_os == "linux" {
        // Ask pkg-config for libmpv search directories on Linux distributions.
        if let Ok(output) = Command::new("pkg-config").args(["--libs-only-L", "mpv"]).output() {
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                for tok in stdout.split_whitespace() {
                    if let Some(path) = tok.strip_prefix("-L") {
                        candidate_dirs.push(PathBuf::from(path));
                    }
                }
            }
        }
        candidate_dirs.extend([
            PathBuf::from("/usr/lib/x86_64-linux-gnu"),
            PathBuf::from("/usr/lib/aarch64-linux-gnu"),
            PathBuf::from("/usr/lib64"),
            PathBuf::from("/usr/lib"),
            PathBuf::from("/usr/local/lib"),
        ]);
    } else if target_os == "macos" {
        candidate_dirs.extend([
            PathBuf::from("/opt/homebrew/lib"),
            PathBuf::from("/usr/local/lib"),
        ]);
    }

    let mut found_dir: Option<PathBuf> = None;
    for dir in candidate_dirs {
        if dir.join("libmpv.dll.a").exists()
            || dir.join("mpv.lib").exists()
            || dir.join("libmpv.so").exists()
            || dir.join("libmpv.so.2").exists()
            || dir.join("libmpv.dylib").exists()
        {
            found_dir = Some(dir);
            break;
        }
    }

    if let Some(dir) = found_dir {
        println!("cargo:rustc-link-search=native={}", dir.display());

        // On Windows, copy libmpv-2.dll beside binaries and test executables.
        if target_os == "windows" {
            let dll_src = dir.join("libmpv-2.dll");
            let alt_dll = dir.join("mpv-2.dll");
            let src = if dll_src.exists() {
                Some(dll_src)
            } else if alt_dll.exists() {
                Some(alt_dll)
            } else {
                None
            };
            if let Some(src_path) = src {
                if let Ok(out_dir) = env::var("OUT_DIR") {
                    if let Some(profile_dir) = find_profile_dir(Path::new(&out_dir)) {
                        let file_name = src_path
                            .file_name()
                            .unwrap_or_else(|| std::ffi::OsStr::new("libmpv-2.dll"));
                        copy_if_missing_or_different(&src_path, &profile_dir.join(file_name));
                        let deps_dir = profile_dir.join("deps");
                        if deps_dir.is_dir() {
                            copy_if_missing_or_different(&src_path, &deps_dir.join(file_name));
                        }
                    }
                }
            }
        }
    }
}

fn find_profile_dir(out_dir: &Path) -> Option<PathBuf> {
    let mut cur = out_dir;
    while let Some(parent) = cur.parent() {
        if cur.file_name().and_then(|n| n.to_str()) == Some("build") {
            return Some(parent.to_path_buf());
        }
        cur = parent;
    }
    None
}

fn copy_if_missing_or_different(src: &Path, dst: &Path) {
    let should_copy = match (fs::metadata(src), fs::metadata(dst)) {
        (Ok(sm), Ok(dm)) => sm.len() != dm.len(),
        (Ok(_), Err(_)) => true,
        _ => false,
    };
    if should_copy {
        let _ = fs::copy(src, dst);
    }
}
