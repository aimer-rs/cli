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
}
