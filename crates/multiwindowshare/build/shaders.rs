use std::{
    error::Error,
    fs,
    io::{self, Write},
    path::Path,
};
use windows::{
    Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile},
    core::s,
};

pub(super) fn compile(root: &Path, output: &Path) -> Result<(), Box<dyn Error>> {
    let source = fs::read(root.join("assets/grid.hlsl"))?;
    writeln!(
        io::stdout().lock(),
        "cargo:rerun-if-changed=assets/grid.hlsl"
    )?;
    for (entry, profile, name) in [
        (s!("VS"), s!("vs_5_0"), "grid.vertex.bin"),
        (s!("PS"), s!("ps_5_0"), "grid.pixel.bin"),
    ] {
        let mut bytecode = None;
        let mut errors = None;
        // SAFETY: compiler inputs are immutable live buffers; returned blobs own their bytecode and diagnostics.
        unsafe {
            if let Err(error) = D3DCompile(
                source.as_ptr().cast(),
                source.len(),
                s!("grid.hlsl"),
                None,
                None,
                entry,
                profile,
                D3DCOMPILE_OPTIMIZATION_LEVEL3,
                0,
                &raw mut bytecode,
                Some(&raw mut errors),
            ) {
                let details = errors
                    .as_ref()
                    .map(|blob| {
                        String::from_utf8_lossy(std::slice::from_raw_parts(
                            blob.GetBufferPointer().cast(),
                            blob.GetBufferSize(),
                        ))
                        .into_owned()
                    })
                    .unwrap_or_default();
                return Err(format!("Compile {name}: {error}: {details}").into());
            }
            let bytecode = bytecode.ok_or("Shader compiler returned no bytecode.")?;
            fs::write(
                output.join(name),
                std::slice::from_raw_parts::<u8>(
                    bytecode.GetBufferPointer().cast(),
                    bytecode.GetBufferSize(),
                ),
            )?;
        }
    }
    Ok(())
}
