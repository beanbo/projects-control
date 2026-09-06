fn main() {
    // tauri-build не объявляет иконку своим входом: без этой строки смена `icons/icon.ico`
    // не пересобирает ресурс Windows, и `.exe` молча остаётся со старой иконкой.
    println!("cargo:rerun-if-changed=icons/icon.ico");
    tauri_build::build()
}
