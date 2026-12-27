use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(out) = Command::new("where.exe").arg("rc.exe").output() {
        if out.status.success() {
            let first = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !first.is_empty() && Path::new(&first).exists() {
                return Some(PathBuf::from(first));
            }
        }
    }

    let kits_root = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = fs::read_dir(kits_root) {
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("x64").join("rc.exe").exists())
            .collect();
        versions.sort();
        if let Some(latest) = versions.pop() {
            return Some(latest.join("x64").join("rc.exe"));
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows" {
        return;
    }

    let icon_path = PathBuf::from("assets/icon.ico");
    if !icon_path.exists() {
        println!("cargo:warning=assets/icon.ico tidak ditemukan, skip embed icon.");
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let rc_file = out_dir.join("mvt_icon.rc");
    let res_file = out_dir.join("mvt_icon.res");

    let abs_icon = fs::canonicalize(&icon_path).unwrap_or(icon_path);
    let icon_str = abs_icon.to_string_lossy().replace('\\', "/");
    // Strip Windows extended-length prefix \\?\ jika ada
    let icon_clean = icon_str.strip_prefix("//?/").unwrap_or(&icon_str);
    let rc_content = format!("1 ICON \"{}\"\r\n", icon_clean);
    fs::write(&rc_file, rc_content).expect("Gagal menulis mvt_icon.rc");

    if let Some(rc_exe) = find_rc_exe() {
        let status = Command::new(rc_exe)
            .args([
                "/nologo",
                "/fo",
                res_file.to_str().unwrap(),
                rc_file.to_str().unwrap(),
            ])
            .status()
            .expect("Gagal menjalankan rc.exe");
        if !status.success() {
            panic!("rc.exe gagal mengkompilasi icon resource");
        }
        println!("cargo:rustc-link-arg-bins={}", res_file.display());
    } else {
        println!("cargo:warning=rc.exe tidak ditemukan, icon exe belum tertanam.");
    }
}
