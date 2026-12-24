//! Local development commands. Never prints secret values.
mod ui;

use std::{
    env,
    error::Error,
    fs,
    path::{Component, Path},
    process::Command,
};

fn main() -> Result<(), Box<dyn Error>> {
    match env::args().nth(1).as_deref() {
        Some("ui") => ui::build(
            env::args().any(|a| a == "--dev"),
            env::args().any(|a| a == "--mobile"),
        ),
        Some("desktop") => ui::desktop(env::args().any(|a| a == "--build-only")),
        Some("secrets") => check_secrets(),
        Some("check") => {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
            for args in [
                vec!["fmt", "--all", "--", "--check"],
                vec![
                    "clippy",
                    "--workspace",
                    "--all-targets",
                    "--locked",
                    "--",
                    "-D",
                    "warnings",
                ],
                // xtask is already built and running. Windows cannot relink the
                // running executable when workspace feature unification differs.
                vec!["build", "--workspace", "--locked", "--exclude", "xtask"],
                vec!["test", "--workspace", "--locked"],
            ] {
                if !Command::new("cargo")
                    .args(args)
                    .current_dir(&root)
                    .status()?
                    .success()
                {
                    return Err("A workspace check failed".into());
                }
            }
            check_secrets()
        }
        None | Some("help") | Some("--help") => {
            println!(
                "cargo xtask ui [--dev] [--mobile]  Generate the self-contained Wasm frontend"
            );
            println!("cargo xtask desktop [--build-only]  Build the frontend and desktop app");
            println!("cargo xtask check    Run formatting, lint, build, tests and secret checks");
            println!("cargo xtask secrets  Check Git-visible project files for common secrets");
            Ok(())
        }
        Some(_) => Err("Unknown command; use cargo xtask help".into()),
    }
}

fn check_secrets() -> Result<(), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let file_list = if let Some(list) = env::var_os("COUNCIL_GIT_FILE_LIST") {
        // A sandbox may allow the parent shell to run Git but not a child process.
        // Accept a precomputed UTF-8 line list, without widening filesystem access.
        fs::read_to_string(list)?
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    } else {
        let output = Command::new("git")
            .args([
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                ".",
            ])
            .current_dir(&root)
            .output()?;
        if !output.status.success() {
            return Err("Secret check requires a Git working tree".into());
        }
        output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|name| !name.is_empty())
            .map(|name| std::str::from_utf8(name).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?
    };
    let mut violations = Vec::new();
    for name in file_list {
        let relative = Path::new(&name);
        if relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err("File list must contain project-relative paths only".into());
        }
        let path = root.join(relative);
        // Deleted tracked files have no content to inspect.
        if !path.is_file() {
            continue;
        }
        let filename = relative
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        let forbidden_file = ((filename == ".env" || filename.starts_with(".env."))
            && filename != ".env.example")
            || (filename.starts_with("client_secret") && filename.ends_with(".json"));
        let forbidden_extension = matches!(
            relative.extension().and_then(|value| value.to_str()),
            Some("pem" | "key" | "p12" | "pfx" | "keystore" | "jks")
        );
        let bytes = fs::read(&path)?;
        let secret_content = std::str::from_utf8(&bytes).is_ok_and(contains_secret);
        if forbidden_file || forbidden_extension || secret_content {
            violations.push(relative.display().to_string());
        }
    }
    violations.sort();
    violations.dedup();
    if !violations.is_empty() {
        for path in violations {
            eprintln!("Potential secret in: {path}");
        }
        return Err("Secret check failed; values were not printed".into());
    }
    println!("Secret check passed (Git-visible files, common credential patterns only).");
    Ok(())
}

fn contains_secret(content: &str) -> bool {
    let private_key = ["-----BEGIN ", "PRIVATE KEY-----"].concat();
    let rsa_private_key = ["-----BEGIN RSA ", "PRIVATE KEY-----"].concat();
    let openssh_private_key = ["-----BEGIN OPENSSH ", "PRIVATE KEY-----"].concat();
    if [private_key, rsa_private_key, openssh_private_key]
        .iter()
        .any(|pattern| content.contains(pattern))
    {
        return true;
    }
    content
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
        .any(|token| {
            [
                ("ghp_", 36),
                ("github_pat_", 40),
                ("sk-", 20),
                ("AIza", 30),
                ("GOCSPX-", 20),
                ("AKIA", 16),
            ]
            .iter()
            .any(|(prefix, length)| {
                token.starts_with(prefix) && token.len() >= prefix.len() + length
            })
        })
}

#[cfg(test)]
mod tests {
    use super::contains_secret;

    #[test]
    fn detects_credentials_without_real_secrets() {
        for (prefix, length) in [
            ("ghp_", 36),
            ("github_pat_", 40),
            ("sk-", 20),
            ("AIza", 30),
            ("GOCSPX-", 20),
            ("AKIA", 16),
        ] {
            assert!(contains_secret(&format!(
                "key='{}{}'",
                prefix,
                "x".repeat(length)
            )));
        }
        assert!(contains_secret(
            &["-----BEGIN ", "PRIVATE KEY-----"].concat()
        ));
        assert!(contains_secret(
            &["-----BEGIN RSA ", "PRIVATE KEY-----"].concat()
        ));
        assert!(contains_secret(
            &["-----BEGIN OPENSSH ", "PRIVATE KEY-----"].concat()
        ));
    }

    #[test]
    fn accepts_empty_configuration_and_documentation() {
        assert!(!contains_secret(
            "OPENAI_API_KEY=\n# API keys stay on the server.\nsk-"
        ));
    }
}
