use std::{
    env,
    error::Error,
    fs,
    io::{self, Write},
    path::PathBuf,
};
#[path = "build/shaders.rs"]
mod shaders;

fn main() -> Result<(), Box<dyn Error>> {
    let version = match env::var("MWS_VERSION") {
        Ok(version) => version,
        Err(env::VarError::NotPresent) => "0.0.0".to_owned(),
        Err(error @ env::VarError::NotUnicode(_)) => return Err(error.into()),
    };
    if !version
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b".-+".contains(&byte))
    {
        return Err("MWS_VERSION contains an invalid character.".into());
    }
    let numeric = version
        .strip_prefix(['v', 'V'])
        .unwrap_or(&version)
        .split(['-', '+'])
        .next()
        .unwrap_or("");
    let mut parts: Vec<u16> = numeric
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()?;
    if parts.len() == 3 {
        parts.push(0);
    }
    if parts.len() != 4 {
        return Err("MWS_VERSION needs three or four version numbers.".into());
    }
    let numbers = parts
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let root =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").ok_or("CARGO_MANIFEST_DIR is missing.")?);
    let output = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR is missing.")?);
    shaders::compile(&root, &output)?;
    let icon = root
        .join("assets/AppIcon.ico")
        .display()
        .to_string()
        .replace('\\', "/");
    let manifest = root
        .join("assets/app.manifest")
        .display()
        .to_string()
        .replace('\\', "/");
    let resource = format!(
        r#"1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904b0"
  BEGIN
   VALUE "CompanyName", "RealWhyKnot\0"
   VALUE "FileDescription", "Share several application windows through Discord as one screenshare, and send their audio to viewers without hearing it yourself.\0"
   VALUE "FileVersion", "{version}\0"
   VALUE "InternalName", "MultiWindowShare\0"
   VALUE "LegalCopyright", "Copyright (c) 2026 RealWhyKnot\0"
   VALUE "OriginalFilename", "MultiWindowShare.exe\0"
   VALUE "ProductName", "MultiWindowShare\0"
   VALUE "ProductVersion", "{version}\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END
"#
    );
    let path = output.join("app.rc");
    fs::write(&path, resource)?;
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "cargo:rerun-if-env-changed=MWS_VERSION")?;
    writeln!(stdout, "cargo:rerun-if-changed=assets/AppIcon.ico")?;
    writeln!(stdout, "cargo:rerun-if-changed=assets/app.manifest")?;
    writeln!(stdout, "cargo:rustc-env=MWS_VERSION={version}")?;
    drop(stdout);
    embed_resource::compile_for_everything(path, embed_resource::NONE).manifest_required()?;
    Ok(())
}
