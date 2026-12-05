use statememory::{cli, BUILD_INFO, DEFAULT_PROFILES};

fn main() {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    if arguments.is_empty() {
        print_identity();
        return;
    }

    match cli::execute(&arguments) {
        Ok(output) => {
            if let Some(text) = output.rendered_text {
                print!("{text}");
                if !text.ends_with('\n') {
                    println!();
                }
            } else {
                println!(
                    "{}",
                    serde_json::to_string(&output.value)
                        .expect("StateMemory command output must serialize")
                );
            }
        }
        Err(error) => {
            eprintln!("statememoryd: {error}");
            std::process::exit(2);
        }
    }
}

fn print_identity() {
    let profiles = DEFAULT_PROFILES
        .iter()
        .map(|profile| profile.as_str())
        .collect::<Vec<_>>()
        .join(",");

    println!(
        "{} {} ({}) - authority={} profiles={}",
        BUILD_INFO.product, BUILD_INFO.version, BUILD_INFO.daemon, BUILD_INFO.authority, profiles
    );
}
