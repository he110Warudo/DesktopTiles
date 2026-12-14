#![windows_subsystem = "windows"]
// Test-only executable copied into an empty, isolated fixture. No overwrite.
fn main() -> std::io::Result<()> {
    let path = std::env::current_exe()?.with_extension("opened");
    std::fs::File::create_new(path)?;
    Ok(())
}
