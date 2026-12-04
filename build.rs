/// release 빌드에만 넣는 관리자 권한 요구.
/// 메이플이 관리자 권한으로 떠 있어서, 그 창을 옮기려면(창 배열) 이 프로그램도 관리자 권한이어야 한다.
/// debug 빌드에 넣지 않는 이유: 매니페스트는 테스트 실행 파일에도 들어가서(`compile_for`로 실행 파일만 골라도 마찬가지),
/// 관리자 권한이 아닌 터미널에서 `cargo test`가 실행되지 못한다 (os error 740).
const REQUIRE_ADMIN: &str = r#"<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
  "#;

fn main() {
    slint_build::compile("ui/app.slint").expect("failed to compile Slint UI");

    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    let mut manifest = std::fs::read_to_string("assets/app.manifest").expect("failed to read assets/app.manifest");
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        let at = manifest.find("<application").expect("app.manifest has no <application>");
        manifest.insert_str(at, REQUIRE_ADMIN);
    }

    // 아이콘은 리소스 ID 1로 들어간다 (트레이 아이콘이 이 ID로 불러온다).
    let mut resource = winresource::WindowsResource::new();
    resource.set_manifest(&manifest);
    resource.set_icon("assets/icon.ico");
    resource.compile().expect("failed to embed Windows resources");
}
