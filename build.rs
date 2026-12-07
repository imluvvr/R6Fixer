//! Embeds the app icon and version information into the Windows executable, so Explorer, the
//! taskbar, shortcuts and "Details" in file properties show them. Does nothing for other targets.

use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let version = env::var("CARGO_PKG_VERSION").expect("cargo sets this");
    let mut parts = version.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
    let (major, minor, patch) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0));

    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("cargo sets this");
    // Forward slashes: both windres and rc.exe accept them, and backslashes would need escaping.
    let icon = Path::new(&manifest_dir).join("assets").join("icon.ico").to_string_lossy().replace('\\', "/");

    let rc = format!(
        r#"1 ICON "{icon}"

1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "imluvvr"
            VALUE "FileDescription", "R6Fixer"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "r6fixer"
            VALUE "LegalCopyright", "MIT License"
            VALUE "OriginalFilename", "r6fixer.exe"
            VALUE "ProductName", "R6Fixer"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
    );

    let out = Path::new(&env::var("OUT_DIR").expect("cargo sets this")).join("r6fixer.rc");
    fs::write(&out, rc).expect("write resource script");
    embed_resource::compile(&out, embed_resource::NONE).manifest_required().expect("embed Windows resources");
}
