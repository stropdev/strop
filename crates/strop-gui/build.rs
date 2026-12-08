fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=strop.rc");
    println!("cargo:rerun-if-changed=strop.ico");
    embed_resource::compile("strop.rc", embed_resource::NONE).manifest_required()?;
    Ok(())
}
