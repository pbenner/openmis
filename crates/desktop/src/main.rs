//! Linux entry point. Endpoints are profiles; directory overrides are explicit.

fn main() -> std::process::ExitCode {
    let arguments = std::env::args_os().skip(1).collect::<Vec<_>>();
    if arguments.len() == 1 && arguments[0] == "--runtime-check" {
        if gtk::major_version() != 3 || gtk::minor_version() < 24 {
            eprintln!("OpenMIS requires GTK 3.24 or newer in the GTK 3 series.");
            return std::process::ExitCode::FAILURE;
        }
        println!(
            "{}",
            serde_json::json!({"application":"OpenMIS","version":env!("CARGO_PKG_VERSION"),"gtk":format!("{}.{}.{}",gtk::major_version(),gtk::minor_version(),gtk::micro_version()),"webview":"WebKitGTK 4.1","credential_store":"Secret Service","architecture":std::env::consts::ARCH})
        );
        return std::process::ExitCode::SUCCESS;
    }
    let result = openmis_desktop::shell::Options::parse(arguments)
        .map_err(|error| error.to_string())
        .and_then(|options| {
            openmis_desktop::shell::run(options).map_err(|error| error.to_string())
        });
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("OpenMIS could not open: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
