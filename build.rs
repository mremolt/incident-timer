//! Windows only: embeds the app icon (Explorer, taskbar, MSI shortcut) and a
//! version resource (Task Manager shows "Incident Timer") into the exe.
//! Uses `rc.exe` for MSVC and `<arch>-w64-mingw32-windres` for GNU builds,
//! also when cross-compiling from Linux.

use std::path::Path;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=packaging/icons/incident-timer.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
    let out_dir = std::env::var("OUT_DIR").expect("set by cargo");
    // Absolute path with forward slashes: works for rc.exe and windres alike,
    // without include-path differences.
    let icon = Path::new(&manifest_dir)
        .join("packaging/icons/incident-timer.ico")
        .to_string_lossy()
        .replace('\\', "/");
    let rc = Path::new(&out_dir).join("incident-timer.rc");
    std::fs::write(&rc, resource_script(&icon)).expect("cannot write the resource script");
    embed_resource::compile(&rc, embed_resource::NONE)
        .manifest_optional()
        .expect("cannot compile the Windows resources");
}

fn resource_script(icon: &str) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let numeric = format!(
        "{},{},{},0",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    format!(
        r#"1 ICON "{icon}"

1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Incident Timer"
      VALUE "FileDescription", "Incident Timer"
      VALUE "ProductName", "Incident Timer"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "LegalCopyright", "MIT License"
      VALUE "OriginalFilename", "incident-timer.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}
