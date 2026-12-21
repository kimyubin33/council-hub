fn main() {
    println!("cargo:rerun-if-changed=../dist");
    println!("cargo:rerun-if-env-changed=COUNCIL_ANDROID_ORG_ID");
    println!("cargo:rerun-if-env-changed=COUNCIL_ANDROID_SERVER_URL");
    assert_eq!(
        std::env::var_os("COUNCIL_ANDROID_SERVER_URL").is_some(),
        std::env::var_os("COUNCIL_ANDROID_ORG_ID").is_some(),
        "Set both public Android server parameters or neither"
    );
    tauri_build::build()
}
