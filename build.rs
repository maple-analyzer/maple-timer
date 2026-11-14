fn main() {
    slint_build::compile("ui/app.slint").expect("failed to compile Slint UI");

    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    // 아이콘은 리소스 ID 1로 들어간다 (트레이 아이콘이 이 ID로 불러온다).
    let mut resource = winresource::WindowsResource::new();
    resource.set_manifest_file("assets/app.manifest");
    resource.set_icon("assets/icon.ico");
    resource.compile().expect("failed to embed Windows resources");
}
