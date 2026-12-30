//! kalino: operate the computer by speaking (or typing).

use kalino::cli::{ended, read, Read};

fn main() {
    std::env::set_var(kalino_voice::onnx::SILENT.0, kalino_voice::onnx::SILENT.1);    // before any thread (its doc)
    one_heap();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    in_one_folder(&argv);
    kalino::screen::prepare();
    let code = match read(&argv) {
        Read::Ended(e) => ended(e),
        Read::Run(cmd, ns) => kalino::cli::run(&cmd, ns),
    };
    if let Some(program) = kalino::update::again() {         // a newer version put in place from the menu
        let why = kalino::update::replace(&program, &kalino::update::again_args(&argv));
        kalino::prompt::say(&kalino_base::lang::tr("Kalino could not start again: {why}", &[("why", &why)]));
    }
    std::process::exit(code);
}

/// Kalino's folder named for every program this one starts (its agent, its ears, an installer), as this one found it,
/// before any thread; the install of this version tidied by its installer (update::tidy), the user told where it went
/// and this process replaced by the program there (where a process can be replaced: elsewhere this one, left whole,
/// goes on); what earlier versions kept elsewhere moved into it (places::gather), the user told once where from, on
/// stderr. Not for kalino --version or --help, which only say something (an installer reads the version).
fn in_one_folder(argv: &[String]) {
    use kalino_base::places;
    let folder = places::kalino();
    std::env::set_var(kalino_wire::folder::VARIABLE, &folder);
    let _ = places::private_folder(&folder);            // the user's alone, made here before anything writes in it
    if argv.iter().any(|a| ["--version", "-h", "--help"].contains(&a.as_str())) {
        return;
    }
    if let Some(moved) = kalino::update::tidy(&kalino::update::program()) {
        let to = moved.parent().unwrap_or(&moved).display().to_string();
        eprintln!("{}", kalino_base::lang::tr("Kalino {version} moved to {folder}",
                                              &[("version", kalino::update::VERSION), ("folder", &to)]));
        if kalino::update::IN_PLACE {
            let _ = kalino::update::replace(&moved, argv);         // returns only where it could not
        }
    }
    let names: Vec<std::ffi::OsString> = [kalino_base::lang::settings(), kalino::providers::providers_file(),
        kalino::providers::keys_of(&kalino::providers::providers_file()), kalino_models::chatgpt::store(),
        kalino_models::chatgpt::host_file(), places::prices_file(), places::agent_token(),
        kalino_voice::models::checked_record(), folder.join(kalino_voice::onnx::LOG), kalino::start::start_lock(),
        folder.join(places::RUNS), folder.join(places::SPEND)]
        .iter().filter_map(|p| p.file_name().map(std::ffi::OsString::from)).collect();
    let from = places::gather(&places::Kept { names: &names, unpacked: kalino_voice::onnx::UNPACKED });
    if !from.is_empty() {
        let from: Vec<String> = from.iter().map(|f| f.display().to_string()).collect();
        eprintln!("{}", kalino_base::lang::tr("Kalino's files were moved from {from} to {folder}",
                                              &[("folder", &folder.display().to_string()),
                                                ("from", &kalino_base::lang::listed(&from))]));
    }
}

/// glibc's allocator gives threads heaps of their own, up to eight per processor, and a run starts threads all along (a
/// look, a plan, an action each): what one heap frees is reused only by the threads that get that heap later, so in a
/// long session the heaps fill with freed pieces and the process grows (an endurance run, 300 steps of kalino
/// start: the heaps held 30 MB, 25 MB of it free). One heap for every thread grows half as fast, and most allocations
/// never take its lock: each thread keeps a cache of small pieces of its own. Elsewhere the system's allocator is left
/// as it is.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn one_heap() {
    extern "C" {
        fn mallopt(param: i32, value: i32) -> i32;
    }
    const M_ARENA_MAX: i32 = -8;        // glibc's malloc.h
    unsafe {
        mallopt(M_ARENA_MAX, 1);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn one_heap() {}
