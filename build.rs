//! Gives the Windows program its icon and version details. Does nothing for other systems.

#[path = "src/icon.rs"]
mod icon;

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let file = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets this")).join("hush.ico");
    fs::write(&file, ico(&[16, 20, 24, 32, 40, 48, 64, 128])).expect("the build folder is writable");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(file.to_str().expect("the build folder has a plain name"))
        .set("ProductName", "Hush")
        .set("FileDescription", "Hush")
        .set("LegalCopyright", "")
        .set_manifest(MANIFEST);
    resource.compile_for("hush").expect("a resource compiler (windres or rc.exe) is needed");
}

/// Runs without administrator rights, knows about sharp screens, and gets the current menus.
const MANIFEST: &str = r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
<requestedExecutionLevel level="asInvoker" uiAccess="false"/>
</requestedPrivileges></security></trustInfo>
<dependency><dependentAssembly>
<assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
</dependentAssembly></dependency>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
</application></compatibility>
<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
</windowsSettings></application>
</assembly>"#;

/// An icon file with one uncompressed 32-bit picture per size.
fn ico(sizes: &[u32]) -> Vec<u8> {
    let mut head = Vec::new();
    let mut body = Vec::new();
    for part in [0u16, 1, sizes.len() as u16] {
        head.extend(part.to_le_bytes());
    }
    for &size in sizes {
        let start = body.len();
        // Twice the height: the colours, then an empty mask.
        for part in [40, size, size * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            body.extend(part.to_le_bytes());
        }
        // Files have one icon, whatever the theme is.
        let pixels = icon::rgba(size, true);
        for row in pixels.chunks((size * 4) as usize).rev() {
            for p in row.chunks(4) {
                body.extend([p[2], p[1], p[0], p[3]]);
            }
        }
        body.resize(body.len() + (size.div_ceil(32) * 4 * size) as usize, 0);
        head.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        head.extend(((body.len() - start) as u32).to_le_bytes());
        head.extend((6 + 16 * sizes.len() as u32 + start as u32).to_le_bytes());
    }
    head.extend(body);
    head
}
