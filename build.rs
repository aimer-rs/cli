use chrono::Local;

fn main() {
    let build_date = Local::now().format("%d-%m-%Y (%H:%M:%S)").to_string();
    println!("cargo:rustc-env=AIMER_BUILD_TIME={build_date}");

    // The revision `aimer inspect` builds its window from; empty outside a checkout.
    let revision = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .unwrap_or_default();
    println!("cargo:rustc-env=AIMER_CLI_REV={}", revision.trim());

    // The framework that window is built from, to tell an outdated one.
    let lock = std::fs::read_to_string("Cargo.lock").unwrap_or_default();
    println!("cargo:rustc-env=AIMER_FRAMEWORK={}", framework(&lock));
}

/// The version of the framework `lock` resolved, followed by its revision when
/// it comes from git.
fn framework(lock: &str) -> String {
    let mut fields = lock
        .lines()
        .skip_while(|line| *line != "name = \"aimer_prendre\"")
        .skip(1)
        .take_while(|line| !line.is_empty());
    let value = |line: &str| line.split('"').nth(1).unwrap_or_default().to_owned();
    let version = fields.next().map(value).unwrap_or_default();
    let revision = fields
        .find(|line| line.starts_with("source = "))
        .and_then(|line| value(line).rsplit_once('#').map(|(_, revision)| revision.to_owned()));
    match revision {
        Some(revision) => format!("{version}+{revision}"),
        None => version,
    }
}
