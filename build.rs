fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    embed_icon_resource();
}

#[cfg(windows)]
fn embed_icon_resource() {
    use std::path::PathBuf;
    use std::process::Command;

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_else(|_| "target".into()));
    let ico_abs = std::fs::canonicalize("assets/icon.ico")
        .map(|p| p.to_string_lossy().replace('/', "\\"))
        .unwrap_or_else(|_| "assets\\icon.ico".to_string());

    let rc_path = out_dir.join("snap_ana_icon.rc");
    let res_path = out_dir.join("snap_ana_icon.res");

    // ID 1 = application icon shown by Explorer, taskbar and shortcuts
    let rc_content = format!("1 ICON \"{}\"\n", ico_abs.replace('\\', "\\\\"));
    if std::fs::write(&rc_path, rc_content).is_err() {
        return;
    }

    let rc_exe = find_rc_exe();
    if let Some(rc) = rc_exe {
        let status = Command::new(rc)
            .arg("/nologo")
            .arg(format!("/fo{}", res_path.display()))
            .arg(&rc_path)
            .status();
        if let Ok(st) = status {
            if st.success() && res_path.exists() {
                println!("cargo:rustc-link-arg-bins={}", res_path.display());
            }
        }
    }
}

#[cfg(windows)]
fn find_rc_exe() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("RC") {
        let pb = std::path::PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    // Check PATH first
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    // Windows Kits default location
    let kits_bin = std::path::PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = std::fs::read_dir(&kits_bin) {
        let mut dirs: Vec<_> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        dirs.sort();
        for ver_dir in dirs.into_iter().rev() {
            let candidate = ver_dir.join("x64").join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
