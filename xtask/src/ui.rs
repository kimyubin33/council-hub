//! Build the webview payload without a package manager or a global CLI.
use std::{env, error::Error, fs, path::PathBuf, process::Command};

const TARGET: &str = "wasm32-unknown-unknown";
const BOOT: &str = r#"import start from "./ui_app.js";
start({ module_or_path: "./ui_app_bg.wasm" }).catch(() => {
    document.getElementById("boot-error").hidden = false;
});
"#;

fn project() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn cargo() -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(project());
    command
}

pub fn build(dev: bool, mobile: bool) -> Result<(), Box<dyn Error>> {
    let root = project();
    let output = root.join(if mobile { "apps/mobile/dist" } else { "dist" });
    let profile = if dev { "debug" } else { "release" };
    let mut build = cargo();
    build
        .args([
            "build", "--locked", "-p", "ui-app", "--lib", "--target", TARGET,
        ])
        .env("CARGO_PROFILE_RELEASE_STRIP", "false")
        .env("CARGO_TARGET_DIR", root.join("target"));
    if mobile {
        build.args(["--features", "mobile"]);
    }
    if !dev {
        build.arg("--release");
    }
    if !build.status()?.success() {
        return Err("Wasm build failed. Check rustup target add wasm32-unknown-unknown".into());
    }
    let binary = root
        .join("target")
        .join(TARGET)
        .join(profile)
        .join("ui_app.wasm");
    fs::create_dir_all(&output)?;
    wasm_bindgen_cli_support::Bindgen::new()
        .web(true)?
        .typescript(false)
        .debug(dev)
        .input_path(binary)
        .generate(&output)?;
    fs::write(output.join("boot.js"), BOOT)?;
    // Only ship application assets. The independent storyboard stays outside the webview.
    for asset in ["index.html", "screen.css", "ink.svg", "landscape.svg"] {
        fs::copy(root.join("ui/app").join(asset), output.join(asset))?;
    }
    if mobile {
        use std::io::Write;
        fs::copy(root.join("ui/app/camera.js"), output.join("camera.js"))?;
        // Retain the mountain shapes without the costly per-pixel displacement
        // and haze filters during Android's first frame.
        let landscape = output.join("landscape.svg");
        let background = fs::read_to_string(&landscape)?
            .replace(" filter=\"url(#ink)\"", "")
            .replace(" filter=\"url(#haze)\"", "");
        fs::write(landscape, background)?;
        let mut sheet = fs::OpenOptions::new()
            .append(true)
            .open(output.join("screen.css"))?;
        sheet.write_all(&fs::read(root.join("ui/app/mobile.css"))?)?;
    }
    if !mobile {
        for asset in ["notifier.html", "notifier.css", "body.svg", "arm.svg"] {
            fs::copy(root.join("ui/notifier").join(asset), output.join(asset))?;
        }
    }
    fs::copy(
        root.join("docs/design/ridges.svg"),
        output.join("ridges.svg"),
    )?;
    fs::copy(
        root.join("apps/desktop/src-tauri/icons/icon.png"),
        output.join("icon.png"),
    )?;
    println!("Built {} ({profile})", output.join("index.html").display());
    Ok(())
}

pub fn desktop(build_only: bool) -> Result<(), Box<dyn Error>> {
    build(true, false)?;
    let action = if build_only { "build" } else { "run" };
    let status = cargo()
        .args([
            action,
            "--locked",
            "--manifest-path",
            "apps/desktop/src-tauri/Cargo.toml",
        ])
        .env("CARGO_TARGET_DIR", project().join("target/desktop"))
        .env_remove("DATABASE_URL")
        .env_remove("TEST_DATABASE_URL")
        .env_remove("PGPASSWORD")
        .env_remove("COUNCIL_DB_PASSWORD")
        .env_remove("COUNCIL_TOTP_KEY")
        .status()?;
    if !status.success() {
        return Err("Desktop app failed".into());
    }
    Ok(())
}
