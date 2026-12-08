use slint_build::{CompilerConfiguration, DefaultTranslationContext};

fn main() {
    let config = CompilerConfiguration::new()
        // translations/<lang>/LC_MESSAGES/bd-app.po, compiled into the binary.
        .with_bundled_translations("translations")
        .with_default_translation_context(DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("failed to compile the Slint UI");

    flags();

    // Executable icon shown by Explorer and the taskbar.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../../assets/icon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icon.ico");
        res.set("FileDescription", "BDownloader");
        res.set("ProductName", "BDownloader");
        // Run with the rights of the user who starts it: never ask for
        // administrator rights (an elevated window cannot be snapped by
        // PowerToys FancyZones), and use the modern common controls.
        res.set_manifest(MANIFEST);
        if let Err(e) = res.compile() {
            println!("cargo:warning=cannot embed the icon: {e}");
        }
    }
}

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;

/// Writes `flags.rs` into OUT_DIR: a table of the country flags of
/// `assets/flags`, sorted by code, each embedded with `include_bytes!`.
/// Used by `src/publicip.rs`.
fn flags() {
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let dir = manifest.join("../../assets/flags");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut codes: Vec<String> = std::fs::read_dir(&dir)
        .expect("assets/flags is readable")
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let code = name.strip_suffix(".svg")?;
            (code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())).then(|| code.to_owned())
        })
        .collect();
    codes.sort();
    let mut out =
        String::from("/// (ISO 3166-1 alpha-2 code, SVG), sorted by code.\npub static FLAGS: &[(&str, &[u8])] = &[\n");
    for code in &codes {
        let path = dir.join(format!("{code}.svg"));
        out.push_str(&format!("    ({code:?}, include_bytes!({:?})),\n", path.display().to_string()));
    }
    out.push_str("];\n");
    let target = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("flags.rs");
    std::fs::write(target, out).expect("cannot write flags.rs");
}
