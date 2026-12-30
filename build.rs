use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-changed=themes");
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let mut files: Vec<_> = fs::read_dir(root.join("themes"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "theme"))
        .collect();
    files.sort();
    let mut code = String::from("pub const BUNDLED: &[(&str, &str)] = &[\n");
    for file in files {
        code.push_str(&format!(
            // Relative to the crate, so a moved checkout can reuse its build directory.
            "({:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), {:?}))),\n",
            file.file_stem().unwrap().to_str().unwrap(),
            format!("/themes/{}", file.file_name().unwrap().to_str().unwrap()),
        ));
    }
    code.push_str("];\n");
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("themes.rs"),
        code,
    )
    .unwrap();
}
