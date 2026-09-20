use statememory::{BUILD_INFO, DEFAULT_PROFILES};

fn main() {
    let profiles = DEFAULT_PROFILES
        .iter()
        .map(|profile| profile.as_str())
        .collect::<Vec<_>>()
        .join(",");

    println!(
        "{} {} ({}) - authority={} profiles={}",
        BUILD_INFO.product,
        BUILD_INFO.version,
        BUILD_INFO.daemon,
        BUILD_INFO.authority,
        profiles
    );
}
