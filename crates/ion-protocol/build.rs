//! Names this build uses for itself and for the folders it saves in.
//!
//! `ION_EDITION=Agency` builds a second app that sits beside the normal one
//! with its own name and data, so a branch can be tried without risk.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ION_EDITION");

    let edition = std::env::var("ION_EDITION").unwrap_or_default();
    let edition = edition.trim();
    assert!(
        edition.chars().all(|letter| letter.is_ascii_alphanumeric()),
        "ION_EDITION may only hold letters and digits"
    );
    let release = std::env::var("PROFILE").is_ok_and(|profile| profile == "release");
    let lower = edition.to_ascii_lowercase();
    let (name, suffix, home) = if !edition.is_empty() {
        (
            format!("Ion {edition}"),
            format!(".{lower}"),
            format!(".ion-{lower}"),
        )
    } else if release {
        ("ion".to_owned(), String::new(), ".ion".to_owned())
    } else {
        ("ion Debug".to_owned(), ".dev".to_owned(), ".ion".to_owned())
    };
    println!("cargo:rustc-env=ION_APP_NAME={name}");
    println!("cargo:rustc-env=ION_APP_ID=io.github.amitksh.ion{suffix}");
    println!("cargo:rustc-env=ION_HOME_FOLDER={home}");
    println!("cargo:rustc-env=ION_BUILD_EDITION={edition}");
}
