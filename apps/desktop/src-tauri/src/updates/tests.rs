use super::*;
use serde_json::{Value, json};
use tauri::test::{mock_builder, mock_context, noop_assets};
type ResultTest<T = ()> = Result<T, Box<dyn std::error::Error>>;

// A disposable, unrelated test key signed this non-executable fixture.
const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDQ0NEExMTQ0NkI1RTI2RjgKUldUNEpsNXJSQkZLUkxja3FwTlp6SWJRZnN6czc0bDlwOUdKSTBsY2JYYS9EZnBHRm1DY3JIVmsK";
const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVUNEpsNXJSQkZLUkNBNklESTdlT0Uya1JlS2hhUzBhTmZid1dCUHlNbGFFb3ZleHFoU01oczlPWmhDNkM5eHJmdjlPM3FZWi9CQkRiQVRFSVNMejEwSGRad3FNa1FObkFJPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3Nzk1NTE5CWZpbGU6ZXhhbXBsZS5iaW4JdmVyc2lvbjoxLjAuMAp3NWc2S2thY05uV3FVTkdpZ3VuUlhaYzlITmpxMjJ6QjE3MGd3WmpkNVQ1cjVMVWNCTEtoTUxLVFA0bmVkSmpoVjZRYWxrZGZROUdnOGFCU2Q2YmtCZz09Cg==";
const SAMPLE: &[u8] = b"MZ-Test package. Not an executable.";

fn make_updater(test_key: bool, allow_preview: bool) -> ResultTest<Updater> {
    build_updater(test_key, allow_preview, None)
}

fn build_updater(
    test_key: bool,
    allow_preview: bool,
    endpoint: Option<String>,
) -> ResultTest<Updater> {
    let cfg: Value = serde_json::from_str(include_str!("../../tauri.conf.json"))?;
    let mut config = cfg["plugins"]["updater"].clone();
    assert_eq!(config["requireSignedVersion"], true);
    assert_eq!(
        config["endpoints"][0],
        "https://github.com/kimyubin33/council-hub/releases/latest/download/latest.json"
    );
    assert_eq!(config["windows"]["installMode"], "passive");
    if test_key {
        config["pubkey"] = Value::String(KEY.into());
    }
    if let Some(endpoint) = endpoint {
        config["endpoints"] = json!([endpoint]);
    }
    let mut context = mock_context(noop_assets());
    context
        .config_mut()
        .plugins
        .0
        .insert("updater".into(), config);
    context.package_info_mut().version = "0.0.0".parse()?;
    let app = mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)?;
    let builder = app.updater_builder().timeout(Duration::from_secs(60));
    let builder = if allow_preview {
        builder
    } else {
        builder.version_comparator(|current, remote| newer(&current, &remote.version))
    };
    Ok(builder.build()?)
}

fn manifest(v: &str) -> Value {
    json!({"version":v,"platforms":{"windows-x86_64":{
        "url":format!("{RELEASES}/v{v}/Council-Hub-{v}-windows-x64-setup.exe"),
        "signature":SIGNATURE
    }}})
}

#[test]
fn stable_only_and_strictly_newer() -> ResultTest {
    let current = Version::parse("0.1.0-alpha.2")?;
    for next in ["0.1.0-alpha.3", "1.0.0-rc.1", "0.0.9", "0.1.1+other"] {
        assert!(!newer(&current, &Version::parse(next)?));
    }
    let stable = Version::parse("0.1.0")?;
    assert!(newer(&current, &stable));
    assert!(!newer(&stable, &stable));
    assert!(newer(&stable, &Version::parse("0.1.1")?));
    Ok(())
}

#[test]
fn secondary_windows_block_install_until_all_exit() -> ResultTest {
    let tmp = tempfile::tempdir()?;
    let first = OtherWindow::register(tmp.path())?;
    let second = OtherWindow::register(tmp.path())?;
    let installer = lock_file(&tmp.path().join("windows.lock"))?;
    assert!(installer.try_lock().is_err());
    drop(first);
    assert!(installer.try_lock().is_err());
    drop(second);
    installer.try_lock()?;
    Ok(())
}

#[test]
fn portable_copy_never_matches_another_install() -> ResultTest {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let exe = root.join("council-desktop.exe");
    fs::write(&exe, b"")?;
    assert!(!installed_at(&exe, root));
    fs::write(root.join("uninstall.exe"), b"")?;
    assert!(installed_at(&exe, root));
    let portable = root.join("portable");
    fs::create_dir(&portable)?;
    let other = portable.join("council-desktop.exe");
    fs::copy(&exe, &other)?;
    assert!(!installed_at(&other, root));
    Ok(())
}

#[tokio::test]
#[ignore = "needs public GitHub release assets, downloads but never installs"]
async fn verify_published_download() -> ResultTest {
    let version = env!("CARGO_PKG_VERSION");
    let endpoint = format!("{RELEASES}/v{version}/latest.json");
    let updater = build_updater(false, true, Some(endpoint))?;
    let update = updater.check().await?.ok_or("no published package")?;
    assert_eq!(update.version, version);
    assert!(allowed(&update));
    let setup = update.download(|_, _| {}, || {}).await?;
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("pending.bin");
    cache(&path, &update, &setup)?;
    assert!(restore(&updater, File::open(path)?).is_some());
    Ok(())
}

#[test]
fn accepts_only_matching_github_assets_and_versions() -> ResultTest {
    let updater = make_updater(true, false)?;
    let valid = updater
        .restore_update(manifest("1.0.0"))?
        .ok_or("missing")?;
    assert!(allowed(&valid));
    valid.verify(SAMPLE)?;
    assert!(valid.verify(b"MZ-changed").is_err());
    assert!(
        updater
            .restore_update(manifest("2.0.0"))?
            .ok_or("missing")?
            .verify(SAMPLE)
            .is_err()
    );
    assert!(updater.restore_update(manifest("1.1.0-alpha.1"))?.is_none());
    let mut other = manifest("1.0.0");
    other["platforms"]["windows-x86_64"]["url"] = json!("https://example.org/setup.exe");
    assert!(!allowed(&updater.restore_update(other)?.ok_or("missing")?));
    let production = make_updater(false, false)?;
    assert!(
        production
            .restore_update(manifest("1.0.0"))?
            .ok_or("missing")?
            .verify(SAMPLE)
            .is_err()
    );
    Ok(())
}

#[test]
fn restart_rechecks_the_cached_file_and_metadata() -> ResultTest {
    let updater = make_updater(true, false)?;
    let update = updater
        .restore_update(manifest("1.0.0"))?
        .ok_or("missing")?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("pending.bin");
    cache(&path, &update, SAMPLE)?;
    let (restored, bytes) = restore(&updater, File::open(&path)?).ok_or("not restored")?;
    assert_eq!(restored.version, "1.0.0");
    assert_eq!(bytes, SAMPLE);
    let mut bad = fs::read(&path)?;
    bad.pop();
    fs::write(&path, bad)?;
    assert!(restore(&updater, File::open(&path)?).is_none());
    fs::write(&path, u32::MAX.to_le_bytes())?;
    assert!(restore(&updater, File::open(&path)?).is_none());
    let mismatched = updater
        .restore_update(manifest("2.0.0"))?
        .ok_or("missing")?;
    cache(&path, &mismatched, SAMPLE)?;
    assert!(restore(&updater, File::open(&path)?).is_none());
    Ok(())
}

#[test]
#[ignore = "requires a signed Windows package and latest.json"]
fn verify_packaged_update() -> ResultTest {
    let folder =
        PathBuf::from(std::env::var_os("COUNCIL_UPDATE_DIR").ok_or("missing test directory")?);
    let raw: Value = serde_json::from_slice(&fs::read(folder.join("latest.json"))?)?;
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(raw["version"], version);
    let updater = make_updater(false, true)?;
    let update = updater
        .restore_update(raw.clone())?
        .ok_or("missing update")?;
    assert!(allowed(&update));
    let name = format!("Council-Hub-{version}-windows-x64-setup.exe");
    let setup = fs::read(folder.join(&name))?;
    assert_eq!(
        update.signature,
        fs::read_to_string(folder.join(format!("{name}.sig")))?.trim()
    );
    update.verify(&setup)?;
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("pending.bin");
    cache(&path, &update, &setup)?;
    assert!(restore(&updater, File::open(&path)?).is_some());
    let stable = make_updater(false, false)?;
    assert_eq!(
        stable.restore_update(raw)?.is_some(),
        Version::parse(version)?.pre.is_empty()
    );
    Ok(())
}
