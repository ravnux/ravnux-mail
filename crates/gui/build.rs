//! Puts the symbol, the version and the manifest into the Windows program.

use std::process::Command;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="RAVNUX.Mail" version="1.0.0.0"/>
  <dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
  </windowsSettings></application>
</assembly>
"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    let var = |n: &str| std::env::var(n).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" || var("CARGO_CFG_TARGET_ENV") != "gnu" {
        return;
    }
    let out = var("OUT_DIR");
    let v = var("CARGO_PKG_VERSION");
    let n = v.replace('.', ",");
    std::fs::write(format!("{out}/app.manifest"), MANIFEST).expect("manifest");
    std::fs::copy("../../assets/icon.ico", format!("{out}/icon.ico")).expect("icon");
    let rc = format!("1 ICON \"icon.ico\"\n1 24 \"app.manifest\"\n1 VERSIONINFO\nFILEVERSION {n},0\nPRODUCTVERSION {n},0\nFILEFLAGSMASK 0x3f\nFILEOS 0x40004\nFILETYPE 1\nBEGIN\nBLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904b0\"\nBEGIN\nVALUE \"CompanyName\", \"RAVNUX\\0\"\nVALUE \"FileDescription\", \"RAVNUX Mail\\0\"\nVALUE \"FileVersion\", \"{v}\\0\"\nVALUE \"InternalName\", \"ravnux-mail\\0\"\nVALUE \"LegalCopyright\", \"(c) 2026 RAVNUX\\0\"\nVALUE \"OriginalFilename\", \"ravnux-mail.exe\\0\"\nVALUE \"ProductName\", \"RAVNUX Mail\\0\"\nVALUE \"ProductVersion\", \"{v}\\0\"\nEND\nEND\nBLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x409, 1200\nEND\nEND\n");
    std::fs::write(format!("{out}/app.rc"), rc).expect("resources");
    let own = if var("CARGO_CFG_TARGET_ARCH") == "x86" { "i686-w64-mingw32-windres" } else { "x86_64-w64-mingw32-windres" };
    let done = [own, "windres"].iter().any(|w| Command::new(w).current_dir(&out).args(["app.rc", "-O", "coff", "-o", "app.res.o"]).status().is_ok_and(|s| s.success()));
    assert!(done, "windres is needed to build for Windows");
    println!("cargo:rustc-link-arg-bins={out}/app.res.o");
}
