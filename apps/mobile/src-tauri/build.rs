fn main() {
    println!("cargo:rerun-if-changed=../dist");
    println!("cargo:rerun-if-env-changed=COUNCIL_ANDROID_ORG_ID");
    println!("cargo:rerun-if-env-changed=COUNCIL_ANDROID_SERVER_URL");
    println!("cargo:rerun-if-env-changed=COUNCIL_ANDROID_TRIAL_CERT");
    if std::env::var_os("COUNCIL_ANDROID_TRIAL_CERT").is_some() {
        let url = std::env::var("COUNCIL_ANDROID_SERVER_URL").unwrap_or_default();
        let port = url
            .strip_prefix("https://127.0.0.1:")
            .and_then(|s| s.parse::<u16>().ok());
        assert!(
            matches!(port, Some(1024..))
                && std::env::var("PROFILE").as_deref() == Ok("debug")
                && std::env::var_os("COUNCIL_ANDROID_FIREBASE_JSON").is_none(),
            "USB trials require a loopback debug build without Firebase"
        );
    }
    assert_eq!(
        std::env::var_os("COUNCIL_ANDROID_SERVER_URL").is_some(),
        std::env::var_os("COUNCIL_ANDROID_ORG_ID").is_some(),
        "Set both public Android server parameters or neither"
    );
    tauri_build::build()
}
